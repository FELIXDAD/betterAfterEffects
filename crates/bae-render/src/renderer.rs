//! The renderer: builds and executes render graphs on the shared GPU context,
//! caches frames, and reads frames back for export.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_gpu::transfer::ImageData;
use bae_gpu::{GpuContext, wgpu};
use bae_model::{PrimPath, StageEvent, Time};

use crate::bars::{ColorBars, PLACEHOLDER_PROVIDER, PLACEHOLDER_SIZE, PlaceholderRef};
use crate::cache::{FrameCache, FrameKey};
use crate::effect::EffectLibrary;
use crate::error::RenderError;
use crate::exec::{DrawBuffer, MaskBuffers, execute};
use crate::footage::FootageCache;
use crate::geom::IRect;
use crate::gpu::Pipelines;
use crate::graph::{self, RenderGraph, SourceResolver};
use crate::input::{CustomContent, FootageRef, RenderComp};
use crate::layer_cache::LayerCache;
use crate::pool::{PoolStats, TexturePool};
use crate::request::{RenderRequest, WorkFormat};
use crate::source::{GpuImage, LayerSource, SourceProviders};
use std::hash::BuildHasher;

/// Renderer settings.
#[derive(Clone, Copy, Debug)]
pub struct RendererConfig {
    /// Frame cache budget in bytes (0 disables the cache). With the `media`
    /// feature the cache also counts against the budget every renderer's and
    /// viewer's rendered frames share (`bae_media::memory::rendered`).
    pub frame_cache_bytes: u64,
    /// Idle bytes the texture pool keeps for reuse.
    pub pool_idle_bytes: u64,
    /// Keep what layers and composites rendered in the GPU's layered cache
    /// ([`crate::layer_cache`]) and draw only what changed.
    pub layer_cache: bool,
    /// Frames are rendered one after another, each once (export): the
    /// layered cache only gets what this renderer drew the same in the frame
    /// before (what stays the same over time). What changes every frame
    /// would only hold textures the pool then has to make again.
    pub batch: bool,
}

impl Default for RendererConfig {
    /// 256 MiB of frames, 128 MiB of idle textures (both GPU memory; an app
    /// has many renderers).
    fn default() -> Self {
        Self {
            frame_cache_bytes: 256 << 20,
            pool_idle_bytes: 128 << 20,
            layer_cache: true,
            batch: false,
        }
    }
}

/// Timing and size of one rendered frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameStats {
    /// Graph nodes.
    pub nodes: usize,
    /// Layer draws (ops) over all composites.
    pub draws: usize,
    /// Texels of all the pictures its effects make, drawn anew or found again.
    pub effect_texels: u64,
    /// GPU draw calls after batching.
    pub draw_calls: usize,
    /// Render passes.
    pub passes: usize,
    /// Mask rasters drawn (rasterised and feathered).
    pub masks_drawn: usize,
    /// Mask rasters reused from the frame before (the same inputs).
    pub masks_reused: usize,
    /// Bytes of mask pages kept for the next frame.
    pub mask_bytes_kept: u64,
    /// CPU time building the graph.
    pub build: Duration,
    /// CPU time encoding and submitting.
    pub encode: Duration,
}

/// A rendered frame: a premultiplied working-format image of the comp (or of
/// the requested ROI), in comp texels at the request resolution.
#[derive(Clone, Debug)]
pub struct RenderedFrame {
    /// The image. `image.rect` is in comp pixels; at reduced resolution each texel
    /// covers `pixel_scale` pixels ([`GpuImage::texel_size`] texels).
    pub image: GpuImage,
    /// The comp.
    pub comp: PrimPath,
    /// Comp time.
    pub time: Time,
    /// Served from the frame cache.
    pub from_cache: bool,
    /// Statistics (zero for cached frames).
    pub stats: FrameStats,
    /// Things that were not rendered faithfully.
    pub warnings: Vec<String>,
    /// Effects that could not render this frame and were left out of it
    /// ([`crate::effect::effect_failed`]).
    pub effect_failures: Vec<crate::effect::EffectFailure>,
    /// Effects that drew this frame with fewer pictures than their settings
    /// ask for ([`crate::effect::effect_short`]).
    pub effect_shortages: Vec<crate::effect::EffectShortage>,
    /// Footage drawn as colour bars in this frame: its file could not be
    /// read ([`crate::footage::footage_failed`]).
    pub footage_failures: Vec<crate::footage::FootageFailure>,
    /// Something was still warming up and is missing (a vector or text layer,
    /// an effect): the frame is not cached and should be drawn again when the
    /// warm-up reports progress (`bae_gpu::warm_up::request_redraw`).
    pub incomplete: bool,
    /// CPU time spent on each top-level layer of the comp, in drawing order,
    /// when [`Renderer::set_layer_times`] is on (AE's Render Time column);
    /// empty otherwise and for cached frames. Drawing the layer into the comp
    /// itself is not included (it is one batched pass for all layers).
    pub layer_times: Vec<(PrimPath, Duration)>,
    /// GPU time per top-level layer, the newest measurement read back (from
    /// a frame or two earlier), when the device has timestamp queries inside
    /// encoders; empty otherwise.
    pub layer_gpu_times: Vec<(PrimPath, Duration)>,
    /// The frame's content key as drawn ([`crate::layer_cache`]): the same
    /// key, the same picture. `None` when it cannot tell (lit 3D layers,
    /// 3D models) or nothing was keyed.
    pub content_key: Option<u64>,
}

/// How [`Renderer::read_rgba8`] treats alpha.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum OutputAlpha {
    /// Straight (unassociated) alpha, as PNG expects.
    #[default]
    Straight,
    /// Premultiplied alpha.
    Premultiplied,
    /// Composited over a background colour (straight RGB), opaque.
    Over([f32; 3]),
    /// Straight colour without alpha, opaque (AE's RGB output with Straight
    /// (Unmatted) colour).
    Unmatted,
    /// The alpha channel as an opaque grey image (AE's Alpha output).
    AlphaGray,
}

/// How a viewer shows a frame (AE's Show Channel and Exposure); display only,
/// never in exports.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Display {
    /// 0 RGB, 1 Red, 2 Green, 3 Blue, 4 Alpha, 5 RGB Straight.
    pub channel: u32,
    /// Show a colour channel in its colour, not grey.
    pub colorize: bool,
    /// Exposure in stops.
    pub exposure: f32,
}

/// Size of the output pass's uniform block.
pub(crate) const OUTPUT_PARAMS_SIZE: u64 = 64;

/// The output pass's uniform block (`output.wgsl` `Params`). `float`: the
/// target is a float format, so colour outside `[0, alpha]` is kept.
pub(crate) fn output_params(alpha: OutputAlpha, float: bool) -> [u8; OUTPUT_PARAMS_SIZE as usize] {
    output_params_display(alpha, float, Display::default())
}

/// [`output_params`] reading the source at `offset` from each output pixel,
/// transparent outside `[0, size)` (export Crop).
pub(crate) fn output_params_cropped(
    alpha: OutputAlpha,
    float: bool,
    offset: [i32; 2],
    size: [u32; 2],
) -> [u8; OUTPUT_PARAMS_SIZE as usize] {
    let mut params = output_params(alpha, float);
    let src = [
        offset[0],
        offset[1],
        size[0].min(i32::MAX as u32) as i32,
        size[1].min(i32::MAX as u32) as i32,
    ];
    params[32..48].copy_from_slice(bytemuck::cast_slice(&src));
    params
}

/// [`output_params`] with a viewer's [`Display`].
fn output_params_display(
    alpha: OutputAlpha,
    float: bool,
    display: Display,
) -> [u8; OUTPUT_PARAMS_SIZE as usize] {
    let (mode, bg) = match alpha {
        OutputAlpha::Premultiplied => (0u32, [0.0f32; 3]),
        OutputAlpha::Straight => (1, [0.0; 3]),
        OutputAlpha::Over(bg) => (2, bg),
        OutputAlpha::Unmatted => (3, [0.0; 3]),
        OutputAlpha::AlphaGray => (4, [0.0; 3]),
    };
    let mut params = [0u8; OUTPUT_PARAMS_SIZE as usize];
    params[..12].copy_from_slice(bytemuck::cast_slice(&bg));
    params[16..20].copy_from_slice(&mode.to_ne_bytes());
    params[20..24].copy_from_slice(&u32::from(float).to_ne_bytes());
    params[12..16].copy_from_slice(&display.exposure.to_ne_bytes());
    params[24..28].copy_from_slice(&display.channel.to_ne_bytes());
    params[28..32].copy_from_slice(&u32::from(display.colorize).to_ne_bytes());
    params
}

/// `frames` for one call (the trait object's lifetime shortened to the borrow).
fn reborrow<'s>(
    frames: &'s mut Option<&mut dyn crate::graph::CompFrames>,
) -> Option<&'s mut dyn crate::graph::CompFrames> {
    match frames {
        Some(f) => Some(&mut **f),
        None => None,
    }
}

/// Layer-aligned sampling cells covering a viewer ROI, in composition pixels.
#[derive(Clone, Copy, Debug)]
pub struct DisplayGrid {
    rect: IRect,
    steps: [u32; 2],
    size: [u32; 2],
}

impl DisplayGrid {
    /// Cover each partially intersected texel at either edge of the region.
    pub fn new(region: IRect, steps: [u32; 2]) -> Self {
        if region.is_empty() {
            return Self {
                rect: IRect::EMPTY,
                steps,
                size: [0, 0],
            };
        }
        let [sx, sy] = steps.map(f64::from);
        let cells = crate::Rect::new(
            f64::from(region.x0) / sx,
            f64::from(region.y0) / sy,
            f64::from(region.x1) / sx,
            f64::from(region.y1) / sy,
        )
        .round_out();
        let rect = IRect::new(
            (f64::from(cells.x0) * sx) as i32,
            (f64::from(cells.y0) * sy) as i32,
            (f64::from(cells.x1) * sx) as i32,
            (f64::from(cells.y1) * sy) as i32,
        );
        let size = cells.size();
        Self { rect, steps, size }
    }
    /// The destination rectangle the viewer draws, including partial edge cells.
    pub fn rect(self) -> IRect {
        self.rect
    }
}

/// Exact-sized display output. Keep the view with the texture so repeated
/// presentations never sample the padding of a working texture.
pub struct OutputTarget {
    view: wgpu::TextureView,
    rect: IRect,
}

impl OutputTarget {
    /// The persistent sampled view used by the viewer registration.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// The covered region in composition pixels after a display conversion.
    pub fn rect(&self) -> IRect {
        self.rect
    }

    /// Exact pixel dimensions of this display target.
    pub fn size(&self) -> [u32; 2] {
        [self.view.texture().width(), self.view.texture().height()]
    }

    /// A new RGBA8 display target of `size` (allocated ahead of the frames
    /// it will hold, such as playback's spare targets).
    pub fn new(device: &wgpu::Device, size: [u32; 2]) -> Self {
        Self::with_format(device, size, wgpu::TextureFormat::Rgba8Unorm)
    }

    /// A display target of `size` in `format` (RGBA8, or Rgba16Float for the
    /// display's extended range: [`Renderer::set_extended_output`]).
    pub fn with_format(
        device: &wgpu::Device,
        [w, h]: [u32; 2],
        format: wgpu::TextureFormat,
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bae-render.output"),
            size: wgpu::Extent3d {
                width: w.max(1),
                height: h.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        OutputTarget {
            view: texture.create_view(&Default::default()),
            rect: IRect::from_size(w, h),
        }
    }
}

pub(crate) struct DisplayOutput {
    grid: Option<DisplayGrid>,
    available: Option<OutputTarget>,
    /// The target's format.
    format: wgpu::TextureFormat,
    uniform: wgpu::Buffer,
    /// Viewer display colour management ([`Renderer::set_display_transform`]).
    color: Option<Arc<crate::display_color::DisplayColor>>,
}

impl DisplayOutput {
    /// Records the conversion of `image`. An `incomplete` frame (something
    /// still warming up) is never shown, so an available target comes back
    /// untouched: it may still be on screen with the last complete frame.
    pub(crate) fn record(
        self,
        device: &wgpu::Device,
        pipelines: &mut Pipelines,
        encoder: &mut wgpu::CommandEncoder,
        image: &GpuImage,
        incomplete: bool,
    ) -> OutputTarget {
        if incomplete && let Some(target) = self.available {
            return target;
        }
        let [w, h] = self.grid.map_or_else(|| image.texel_size(), |g| g.size);
        let format = self.format;
        let mut target = self
            .available
            .filter(|t| t.size() == [w.max(1), h.max(1)] && t.view.texture().format() == format)
            .unwrap_or_else(|| OutputTarget::with_format(device, [w, h], format));
        target.rect = self.grid.map_or(image.rect, |g| g.rect);
        crate::exec::record_output_pass(
            device,
            pipelines,
            encoder,
            image,
            target.view(),
            format,
            &self.uniform,
            self.color.as_deref(),
        );
        target
    }
}

/// [`Renderer::set_display_transform`]'s transform and its prepared form.
struct DisplayColorState {
    hash: u64,
    transform: bae_color::ColorTransform,
    prepared: Option<Arc<crate::display_color::DisplayColor>>,
}

/// The GPU compositor.
pub struct Renderer {
    gpu: Arc<GpuContext>,
    pipelines: Pipelines,
    pool: TexturePool,
    draws: DrawBuffer,
    output_uniform: Option<([u8; OUTPUT_PARAMS_SIZE as usize], wgpu::Buffer)>,
    /// Viewer display colour management: the transform (by content hash) and,
    /// once its pipeline is ready, its bound values.
    display_color: Option<DisplayColorState>,
    /// Viewer output in the display's extended range (HDR previews): float
    /// targets keeping values above 1 ([`Renderer::set_extended_output`]).
    extended: bool,
    /// Receiver-space shadow maps kept across frames.
    shadow_maps: crate::exec::shadowmap::ShadowMapCache,
    readback_target: Option<OutputTarget>,
    mask_buffers: MaskBuffers,
    frames: FrameCache<GpuImage>,
    /// The layered cache this renderer shares with the others on its GPU.
    layers: Option<LayerCache>,
    stills: crate::layer_cache::Stills,
    /// Content key of each frame in `frames` as drawn ([`crate::layer_cache`]):
    /// an edit that changed nothing drawn finds the frame again.
    roots: rustc_hash::FxHashMap<FrameKey, u64>,
    /// An effect of the last frame goes on when it is rendered again.
    unfinished: bool,
    /// A lookup hint only. The image stays in the budgeted frame cache.
    last_frame: Option<FrameKey>,
    /// The effect whose input histogram Effect Controls shows
    /// ([`Renderer::set_histogram_probe`]), and the content key of the input
    /// the last histogram was taken of.
    probe: Option<(PrimPath, Option<u64>)>,
    probe_pass: crate::probe::HistogramPass,
    histogram: Arc<crate::probe::Readback>,
    /// Batch renderers ([`RendererConfig::batch`]) and previews rendering
    /// frames one after another ([`Renderer::set_continuous_preview`]): the
    /// content keys of what the last frame drew.
    drawn_before: Option<rustc_hash::FxHashSet<u64>>,
    /// Content keys of the composites the last frame let an effect overwrite
    /// instead of keeping them in the layered cache.
    overwritten_before: rustc_hash::FxHashSet<u64>,
    /// [`RendererConfig::batch`].
    batch: bool,
    footage: FootageCache,
    /// AE's colour bars for footage that is missing or cannot be read.
    placeholders: Placeholders,
    providers: SourceProviders,
    effects: EffectLibrary,
    /// Measure per-layer render times ([`RenderedFrame::layer_times`]).
    layer_times: bool,
    /// `sampleImage` read-backs in flight.
    sample_jobs: crate::sample::SampleJobs,
    /// Timestamp queries for per-layer GPU times (created when needed).
    gpu_timer: Option<crate::gpu_timer::GpuTimer>,
    /// The newest per-layer GPU times read back.
    gpu_times: Vec<(PrimPath, Duration)>,
    /// Worker renderers: frames go to the GPU a little at a time so the UI's
    /// frames are never queued behind a heavy one ([`Renderer::yield_to_ui`]).
    paced: bool,
    /// Finishes and submits large frames in parts while they are recorded.
    submitter: crate::exec::submitter::Submitter,
    /// The pool's idle budget before the GPU memory scale.
    #[cfg_attr(not(feature = "media"), allow(dead_code))]
    pool_idle_bytes: u64,
    /// `bae_media::memory::epoch` when the caches last followed it.
    #[cfg_attr(not(feature = "media"), allow(dead_code))]
    memory_epoch: u64,
    /// [`bae_gpu::stopped_submissions`] when what is kept was last whole.
    stopped: u64,
}

impl std::fmt::Debug for Renderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Renderer")
            .field("gpu", &self.gpu.summary())
            .field("pool", &self.pool)
            .field("frames", &self.frames.stats())
            .finish_non_exhaustive()
    }
}

/// Colour bars by item, with or without the name.
type Placeholders = rustc_hash::FxHashMap<PlaceholderRef, Arc<dyn LayerSource>>;

/// The CPU-built graph and its exact input for ordered playback submission.
/// It has no encoder, transient targets or pending writes to the GPU.
pub struct PreparedFrame {
    comp: Arc<RenderComp>,
    request: RenderRequest,
    plan: Built,
}

/// How much of the GPU's memory an image an effect asks for may take: a third of what BAE
/// may use of the card's own, a gigabyte at least. (Not of what the system lets it use
/// now, which gets less as other programs take theirs.)
fn largest_image() -> Option<u64> {
    #[cfg(feature = "media")]
    {
        use bae_media::memory::{gpu_memory, max_percent};
        gpu_memory().map(|m| (m.total / 300 * u64::from(max_percent())).max(1 << 30))
    }
    #[cfg(not(feature = "media"))]
    None
}

/// How much of the GPU's memory textures of the last few frames may take while
/// frames are rendered one after another ([`TexturePool::set_working_budget`]):
/// an eighth of BAE's limit, nothing while it is over it.
fn working_budget() -> u64 {
    const UNKNOWN: u64 = 1 << 30;
    #[cfg(feature = "media")]
    {
        if bae_media::memory::under_pressure() {
            return 0;
        }
        bae_media::memory::gpu_memory().map_or(UNKNOWN, |memory| memory.limit() / 8)
    }
    #[cfg(not(feature = "media"))]
    UNKNOWN
}

/// [`RenderError::NoMemory`], and who has it.
pub(crate) fn no_memory() -> RenderError {
    RenderError::NoMemory(who_has_it())
}

/// Which other programs have the card's memory, for an error; empty if none stands out.
fn who_has_it() -> String {
    #[cfg(feature = "media")]
    if let Some(crowded) = bae_media::memory::crowded_now() {
        return format!(": {}", crowded.who());
    }
    String::new()
}

struct Built {
    graph: RenderGraph,
    warnings: Vec<String>,
    failures: Vec<crate::footage::FootageFailure>,
    build: Duration,
}

enum Plan<'a> {
    Build(Option<&'a mut dyn graph::CompFrames>),
    Built(Box<Built>),
    Layer(Box<Built>),
}

struct Resolver<'a> {
    footage: &'a mut FootageCache,
    /// The bits per channel of the frame's project.
    depth: crate::footage::Depth,
    placeholders: &'a mut Placeholders,
    providers: &'a SourceProviders,
    warnings: Vec<String>,
    /// Where the pictures of layers are kept.
    stills: Option<&'a mut crate::layer_cache::Stills>,
}

impl Resolver<'_> {
    /// AE's colour bars for `footage`, at the item's size with its name.
    fn placeholder(&mut self, footage: &FootageRef) -> Result<Arc<dyn LayerSource>, RenderError> {
        let placeholder = PlaceholderRef {
            name: footage.name.clone(),
            size: footage.size.unwrap_or(PLACEHOLDER_SIZE),
        };
        if let Some(source) = self.placeholders.get(&placeholder) {
            return Ok(source.clone());
        }
        let source = match self.providers.get(PLACEHOLDER_PROVIDER) {
            None => ColorBars::unlabeled(&placeholder),
            Some(provider) => {
                let content = CustomContent {
                    provider: PLACEHOLDER_PROVIDER.into(),
                    prim: footage.asset.clone(),
                    size: Some(placeholder.size),
                    hash: {
                        use std::hash::{Hash, Hasher};
                        let mut hasher = rustc_hash::FxHasher::default();
                        placeholder.hash(&mut hasher);
                        hasher.finish()
                    },
                    data: Arc::new(placeholder.clone()),
                };
                match provider.source(&content) {
                    Ok(source) => source,
                    // The fonts are still loading: drawn with the name later.
                    Err(error) if error.is_warming_up() => return Err(error),
                    Err(error) => {
                        self.warnings.push(format!("{}: {error}", footage.asset));
                        ColorBars::unlabeled(&placeholder)
                    }
                }
            }
        };
        self.placeholders.insert(placeholder, source.clone());
        Ok(source)
    }
}

/// Why footage without a file is colour bars ([`crate::FailedFootage`]).
pub const FILE_IS_MISSING: &str = "the file is missing";

impl SourceResolver for Resolver<'_> {
    fn footage(
        &mut self,
        footage: &FootageRef,
    ) -> Result<Option<Arc<dyn LayerSource>>, RenderError> {
        let Some(file) = &footage.file else {
            self.warnings.push(format!(
                "{}: the file of {} is missing; colour bars are drawn",
                footage.asset, footage.name
            ));
            crate::footage::footage_missing(&footage.name, FILE_IS_MISSING);
            return self.placeholder(footage).map(Some);
        };
        let depth = crate::footage::Depth {
            clips: self.depth.clips && !footage.color.whole,
            ..self.depth
        };
        match self.footage.get(file, footage, depth) {
            Ok(Some(source)) => Ok(Some(source)),
            Ok(None) => Err(crate::warming_up("a footage decoder")),
            // Not silently transparent (a codec the system lacks): AE's bars.
            Err(message) => {
                self.warnings.push(format!(
                    "{message}; colour bars are drawn for {}",
                    footage.name
                ));
                let note = if file.exists() {
                    crate::footage::footage_failed
                } else {
                    crate::footage::footage_missing
                };
                note(&file.display().to_string(), &message);
                self.placeholder(footage).map(Some)
            }
        }
    }

    fn custom(&mut self, content: &CustomContent) -> Result<Arc<dyn LayerSource>, RenderError> {
        self.providers.resolve(content)
    }

    fn outlines(&mut self, content: &CustomContent) -> Option<Arc<crate::source::Outlines>> {
        self.providers.get(&content.provider)?.outlines(content)
    }

    fn paths(&mut self, content: &CustomContent) -> Option<Arc<[bae_model::BezierPath]>> {
        self.providers.get(&content.provider)?.paths(content)
    }

    fn planes(&mut self, content: &CustomContent) -> Option<Arc<[crate::source::ContentPlane]>> {
        self.providers.get(&content.provider)?.planes(content)
    }

    fn moving(&mut self, contents: &[CustomContent]) -> Option<Vec<crate::MovingContent>> {
        let provider = &contents.first()?.provider;
        if contents.iter().any(|c| c.provider != *provider) {
            return None;
        }
        self.providers.get(provider)?.moving(contents)
    }

    fn is_still(&mut self, layer: &PrimPath, content: u64, shown: crate::IRect) -> bool {
        (self.stills.as_mut()).is_some_and(|stills| stills.is_still(layer, content, shown))
    }
}

impl Renderer {
    /// A renderer on the shared GPU context with default settings.
    pub fn new(gpu: Arc<GpuContext>) -> Self {
        Self::with_config(gpu, RendererConfig::default())
    }

    /// A renderer with explicit settings.
    pub fn with_config(gpu: Arc<GpuContext>, config: RendererConfig) -> Self {
        let pipelines = Pipelines::new(&gpu);
        Self {
            pipelines,
            pool: TexturePool::new(config.pool_idle_bytes),
            pool_idle_bytes: config.pool_idle_bytes,
            memory_epoch: 0,
            stopped: bae_gpu::stopped_submissions(),
            draws: DrawBuffer::default(),
            output_uniform: None,
            display_color: None,
            extended: false,
            shadow_maps: Default::default(),
            readback_target: None,
            mask_buffers: MaskBuffers::default(),
            frames: FrameCache::shared(config.frame_cache_bytes),
            layers: config.layer_cache.then(|| LayerCache::shared(&gpu)),
            stills: Default::default(),
            roots: Default::default(),
            unfinished: false,
            last_frame: None,
            probe: None,
            probe_pass: Default::default(),
            histogram: Default::default(),
            drawn_before: config.batch.then(Default::default),
            overwritten_before: Default::default(),
            batch: config.batch,
            footage: FootageCache::new(gpu.clone()),
            placeholders: Placeholders::default(),
            providers: SourceProviders::new(),
            effects: EffectLibrary::new(),
            layer_times: false,
            sample_jobs: Default::default(),
            gpu_timer: None,
            gpu_times: Vec::new(),
            paced: false,
            submitter: Default::default(),
            gpu,
        }
    }

    /// Measures how long each top-level layer takes to render (AE's Render
    /// Time column, [`RenderedFrame::layer_times`]). Off by default: it times
    /// every graph node.
    /// For renderers on worker threads (playback, live drags, caching): each
    /// frame reaches the GPU in parts of a few milliseconds, each once the GPU
    /// has done the one before, so the UI thread's frames get the GPU in
    /// between however heavy the comp. Never on the UI thread: it would wait.
    pub fn yield_to_ui(&mut self, on: bool) {
        self.paced = on;
    }

    /// Frames are rendered one after another (export, the render queue):
    /// the textures each frame used stay for the next one outside the memory
    /// budgets. Off (the renders stop) gives back what the budgets do not
    /// hold at once. Only textures of the bucketed size are reused: a frame
    /// renders the same bytes whatever the pool holds.
    pub fn set_continuous(&mut self, on: bool) {
        self.budget_pool();
        self.pool.set_continuous(on);
        self.pool.set_reuse_larger(false);
        if !on {
            self.mask_buffers.release();
        }
        if !self.batch {
            self.drawn_before = None;
        }
    }

    /// [`Self::set_continuous`] for an interactive preview (the viewer,
    /// playback, RAM preview): the pool also reuses free textures larger than
    /// asked for ([`TexturePool::set_reuse_larger`]), so frames whose working
    /// images change size a little every frame make almost no new textures,
    /// and a few pixels may round differently (well under one 8-bit step).
    /// While it is on, the layered cache gets only what this renderer drew
    /// the same in the frame before, as a batch renderer's: what changes from
    /// frame to frame (a moving layer and its effects) would never be found
    /// again, and would hold textures and the GPU budget the pool then lacks.
    pub fn set_continuous_preview(&mut self, on: bool) {
        self.budget_pool();
        self.pool.set_continuous(on);
        self.pool.set_reuse_larger(on);
        if !on {
            self.mask_buffers.release();
        }
        if !self.batch {
            self.drawn_before = on.then(Default::default);
        }
    }

    pub fn set_layer_times(&mut self, on: bool) {
        self.layer_times = on;
        if on && self.gpu_timer.is_none() {
            self.gpu_timer = crate::gpu_timer::GpuTimer::new(self.gpu.device());
        }
        if !on {
            self.gpu_timer = None;
            self.gpu_times.clear();
        }
    }

    /// The shared GPU context.
    pub fn gpu(&self) -> &Arc<GpuContext> {
        &self.gpu
    }

    /// Hash the pixels with camera/light dependencies from the installed effects.
    pub fn content_hash(&self, comp: &RenderComp) -> u64 {
        use std::hash::Hasher;
        let mut h = rustc_hash::FxHasher::default();
        comp.hash_content(&mut h, Some(&self.effects));
        h.finish()
    }

    /// Effect implementations (register built-in and plugin effects here).
    pub fn effects_mut(&mut self) -> &mut EffectLibrary {
        &mut self.effects
    }

    /// Takes the effects of the app's `Registry<dyn Effect>` (built-in and
    /// plugin effects, see [`EffectLibrary::sync`]); cached frames are dropped
    /// when the set changed. Cheap when nothing changed: call every frame.
    pub fn sync_effects(&mut self, registry: &bae_app::Registry<dyn crate::Effect>) -> bool {
        let changed = self.effects.sync(registry);
        if changed {
            self.frames.clear();
            self.clear_layers();
        }
        changed
    }

    /// Layer source providers (05's vectors and text, plugin generators).
    pub fn providers_mut(&mut self) -> &mut SourceProviders {
        // Colour bars drawn without a name provider get one.
        self.placeholders.clear();
        self.clear_layers();
        &mut self.providers
    }

    /// The frame cache (statistics, cached times for the timeline).
    pub fn frame_cache(&self) -> &FrameCache<GpuImage> {
        &self.frames
    }

    /// Changes the frame cache budget (0 disables caching).
    pub fn set_frame_cache_budget(&mut self, bytes: u64) {
        self.frames.set_budget(bytes);
    }

    /// Texture pool statistics.
    pub fn pool_stats(&self) -> PoolStats {
        self.pool.stats()
    }

    /// Times of `comp` with a cached frame (the timeline's green bar).
    pub fn cached_frames(&self, comp: &PrimPath) -> Vec<Time> {
        self.frames.cached_times(comp)
    }

    /// Drops cached frames affected by `event`; returns how many.
    pub fn invalidate(&mut self, event: &StageEvent) -> usize {
        self.frames.invalidate(event)
    }

    /// Switch to a new preview file snapshot. The shared decoder cache has
    /// already been updated by the scanner. Retry cold opens on workers.
    #[cfg(feature = "media")]
    pub fn refresh_preview_footage(&mut self) {
        self.footage.refresh_preview();
        self.frames.clear();
        self.clear_layers();
    }

    /// `comp` is what playback shows `within` a second or less (`None`: it goes backwards),
    /// drawn as `request` says: its files are opened, and its still pictures and the first
    /// frames of the movies that begin by then decoded, in the background.
    #[cfg(feature = "media")]
    pub fn footage_ahead(&self, comp: &RenderComp, request: &RenderRequest, within: Option<Time>) {
        let full_floats = self.footage_depth(request).full_floats;
        let drawn = (request.resolution.scale(), full_floats);
        self.footage.ahead(comp, drawn, within);
    }

    /// Has the footage of an export's frames, the first at `start`, ready before they are
    /// drawn.
    pub(crate) fn coming_footage(
        &self,
        request: &RenderRequest,
        start: Time,
    ) -> crate::footage::Coming {
        let full_floats = self.footage_depth(request).full_floats;
        (self.footage).coming(request.resolution.scale(), full_floats, start)
    }

    /// Shares a media library so footage frames are decoded and cached once for every consumer.
    #[cfg(feature = "media")]
    pub fn set_media_library(&mut self, library: Arc<bae_media::MediaLibrary>) {
        self.footage.set_library(library);
        self.frames.clear();
        self.clear_layers();
    }

    /// The media library footage is decoded through: the one given to
    /// [`Self::set_media_library`], else the one every renderer on this GPU
    /// shares.
    #[cfg(feature = "media")]
    pub fn media_library(&self) -> &Arc<bae_media::MediaLibrary> {
        self.footage.library()
    }

    /// Original channel names and picker data (the file's own numbers) for a
    /// frame already decoded by this renderer.
    pub fn footage_channels(
        &self,
        footage: &FootageRef,
    ) -> Option<Arc<bae_gpu::channels::ChannelInfo>> {
        self.footage.channels(footage)
    }

    /// Closes every open footage file so the next frame reopens them (after
    /// files changed on disk or assets were relinked).
    pub fn reload_footage(&mut self) {
        self.footage.clear();
        self.frames.clear();
        self.clear_layers();
    }

    /// Drops what was drawn or uploaded before the system stopped a
    /// submission: any of it may be missing in part.
    fn forget_stopped(&mut self) {
        let stopped = bae_gpu::stopped_submissions();
        if self.stopped == stopped {
            return;
        }
        self.stopped = stopped;
        self.reload_footage();
        self.roots.clear();
        self.placeholders.clear();
        self.shadow_maps = Default::default();
        self.mask_buffers.release();
        self.output_uniform = None;
    }

    /// The layered cache this renderer uses (`None`: off,
    /// [`RendererConfig::layer_cache`]).
    pub fn layer_cache(&self) -> Option<&LayerCache> {
        self.layers.as_ref()
    }

    /// Uses `cache` as its layered cache (`None`: none), e.g. a
    /// [`LayerCache::private`] one.
    pub fn set_layer_cache(&mut self, cache: Option<LayerCache>) {
        self.layers = cache;
    }

    /// Drops the layered cache (what its keys stand for changed).
    fn clear_layers(&self) {
        if let Some(layers) = &self.layers {
            layers.clear();
        }
    }

    /// The working format actually used for `request` (RGBA32F falls back to
    /// RGBA16F when the device cannot filter and blend 32-bit floats).
    pub fn work_format(&self, request: &RenderRequest) -> wgpu::TextureFormat {
        let needed = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
        if (request.format == WorkFormat::Rgba32Float || request.depth == crate::BitDepth::Float32)
            && self.gpu.features().contains(needed)
        {
            wgpu::TextureFormat::Rgba32Float
        } else {
            wgpu::TextureFormat::Rgba16Float
        }
    }

    /// What that means for footage.
    fn footage_depth(&self, request: &RenderRequest) -> crate::footage::Depth {
        crate::footage::Depth {
            clips: request.depth.clamps(),
            full_floats: self.work_format(request) == wgpu::TextureFormat::Rgba32Float,
        }
    }

    /// Renders `comp` (already evaluated at its time) under `request`.
    pub fn render_frame(
        &mut self,
        comp: &RenderComp,
        request: &RenderRequest,
    ) -> Result<RenderedFrame, RenderError> {
        self.render_frame_with(comp, request, None)
    }

    /// [`Renderer::render_frame`] with other frames of the comp for effects
    /// that read them (`crate::eval::EvaluatorFrames`). Such frames are not
    /// kept in the frame cache.
    pub fn render_frame_with(
        &mut self,
        comp: &RenderComp,
        request: &RenderRequest,
        frames: Option<&mut dyn crate::graph::CompFrames>,
    ) -> Result<RenderedFrame, RenderError> {
        Ok(self
            .render(comp, request, Plan::Build(frames), None, None)?
            .0)
    }

    /// [`Renderer::render_frame_with`] followed by [`Renderer::output_texture`]
    /// in one GPU submission (the viewer path). When the frame is incomplete,
    /// `available` comes back untouched (still holding the frame shown).
    pub fn render_frame_output(
        &mut self,
        comp: &RenderComp,
        request: &RenderRequest,
        frames: Option<&mut dyn crate::graph::CompFrames>,
        alpha: OutputAlpha,
        available: Option<OutputTarget>,
    ) -> Result<(RenderedFrame, OutputTarget), RenderError> {
        self.render_frame_output_over(comp, request, frames, alpha, available, None)
    }

    /// [`Renderer::render_frame_output`] onto a target that shows the frame
    /// with content key `shown` (converted the same way): when the frame
    /// comes out the same picture, the target comes back as it is, with no
    /// GPU work at all.
    pub fn render_frame_output_over(
        &mut self,
        comp: &RenderComp,
        request: &RenderRequest,
        frames: Option<&mut dyn crate::graph::CompFrames>,
        alpha: OutputAlpha,
        available: Option<OutputTarget>,
        shown: Option<u64>,
    ) -> Result<(RenderedFrame, OutputTarget), RenderError> {
        let output = self.display_output(output_params(alpha, false), None, available);
        let (frame, target) =
            self.render(comp, request, Plan::Build(frames), Some(output), shown)?;
        Ok((frame, target.expect("display output requested")))
    }

    /// Content keys of `graph`'s nodes under `request`
    /// ([`crate::layer_cache::content_keys`]).
    fn content_keys(&self, graph: &RenderGraph, request: &RenderRequest) -> Vec<Option<u64>> {
        let salt = rustc_hash::FxBuildHasher.hash_one((
            self.work_format(request),
            graph.depth,
            graph.blend_gamma.map(f32::to_bits),
            RenderRequest {
                roi: None,
                ..*request
            }
            .fingerprint(),
        ));
        crate::layer_cache::content_keys(graph, salt)
    }

    /// The content key `comp` would be drawn with under `request`
    /// ([`RenderedFrame::content_key`]), planned without drawing anything: a
    /// frame kept through an edit is the same picture when its key is.
    pub fn content_key(
        &mut self,
        comp: &RenderComp,
        request: &RenderRequest,
        frames: Option<&mut dyn crate::graph::CompFrames>,
    ) -> Result<Option<u64>, RenderError> {
        let depth = self.footage_depth(request);
        let mut resolver = Resolver {
            footage: &mut self.footage,
            depth,
            placeholders: &mut self.placeholders,
            providers: &self.providers,
            warnings: Vec::new(),
            stills: None,
        };
        let graph = graph::build_with(comp, request, &mut resolver, &self.effects, frames)?;
        if graph.incomplete {
            return Ok(None);
        }
        Ok(self.content_keys(&graph, request)[graph.output.index()])
    }

    /// [`Renderer::content_key`] of a frame that is planned already.
    pub fn prepared_key(&self, frame: &PreparedFrame) -> Option<u64> {
        let graph = &frame.plan.graph;
        let keys = (!graph.incomplete).then(|| self.content_keys(graph, &frame.request))?;
        keys[graph.output.index()]
    }

    /// Asks for the input histogram of the effect instance `effect` (AE's
    /// Levels histogram in Effect Controls): frames draw that effect's input
    /// again until a histogram of the current input is taken, then come from
    /// the caches as usual. `None` stops.
    pub fn set_histogram_probe(&mut self, effect: Option<PrimPath>) {
        if effect.is_some() {
            // Made in the background the first time.
            self.probe_pass.ready(self.gpu.device());
        }
        if self.probe.as_ref().map(|(p, _)| p) != effect.as_ref() {
            self.probe = effect.map(|e| (e, None));
        }
    }

    /// Whether the probed effect's histogram is still to be taken and can be
    /// (the next frame should be drawn).
    pub fn histogram_pending(&self) -> bool {
        self.probe.as_ref().is_some_and(|(_, key)| key.is_none()) && self.probe_pass.is_ready()
    }

    /// Whether the probed effect's histogram was taken of the input it had
    /// in the frame drawn last.
    pub fn histogram_taken(&self) -> bool {
        self.probe.as_ref().is_some_and(|(_, key)| key.is_some())
    }

    /// The latest histogram taken ([`Renderer::set_histogram_probe`]).
    pub fn histogram(&self) -> Option<Arc<crate::probe::Histogram>> {
        self.histogram.latest()
    }

    /// The histogram of the frame drawn last, once it is read back (blocking).
    /// [`Self::wait_idle`] is not enough: another thread that polls the device may
    /// have taken the finished read and not have stored it yet.
    pub fn wait_histogram(&self) -> Result<Option<Arc<crate::probe::Histogram>>, RenderError> {
        self.gpu.wait_until(|| !self.histogram.is_reading())?;
        Ok(self.histogram())
    }

    /// The most bytes an image an effect asks for may take (else it follows the GPU's
    /// memory): for tests.
    #[doc(hidden)]
    pub fn set_effect_room(&mut self, bytes: u64) {
        self.pool.set_largest(bytes);
    }

    fn budget_pool(&mut self) {
        self.pool.set_working_budget(working_budget());
        if let Some(bytes) = largest_image() {
            self.pool.set_largest(bytes);
        }
    }

    /// While GPU memory is over BAE's limit the frame cache and the idle
    /// textures shrink (`bae_media::memory::cache_scale`), and grow back
    /// with it.
    #[cfg_attr(not(feature = "media"), allow(clippy::needless_pass_by_ref_mut))]
    fn follow_gpu_memory(&mut self) {
        #[cfg(feature = "media")]
        {
            let epoch = bae_media::memory::epoch();
            if epoch == self.memory_epoch {
                return;
            }
            self.memory_epoch = epoch;
            self.frames.fit();
            if let Some(layers) = &self.layers {
                layers.fit();
            }
            self.pool
                .set_idle_budget(bae_media::memory::scaled(self.pool_idle_bytes));
            self.budget_pool();
            if bae_media::memory::under_pressure() {
                self.mask_buffers.release();
                self.pool.trim();
            }
        }
    }

    fn build_graph(
        &mut self,
        comp: &RenderComp,
        request: &RenderRequest,
        frames: Option<&mut dyn graph::CompFrames>,
    ) -> Result<Built, RenderError> {
        let started = Instant::now();
        self.stills.next_frame();
        // Failures of this frame's footage only.
        let _ = crate::footage::take_footage_failures();
        let depth = self.footage_depth(request);
        let mut resolver = Resolver {
            footage: &mut self.footage,
            depth,
            placeholders: &mut self.placeholders,
            providers: &self.providers,
            warnings: Vec::new(),
            stills: self.layers.is_some().then_some(&mut self.stills),
        };
        let graph = graph::build_with(comp, request, &mut resolver, &self.effects, frames)?;
        let mut warnings = resolver.warnings;
        warnings.extend(graph.warnings.iter().cloned());
        let build = started.elapsed();

        // Footage diagnostics belong to the thread that opened the source.
        let failures = crate::footage::take_footage_failures();
        Ok(Built {
            graph,
            warnings,
            failures,
            build,
        })
    }

    /// Draw a layer in its own coordinates, stopping at the requested
    /// effect. A layer is never a composited frame in the frame cache.
    pub fn render_layer(
        &mut self,
        comp: &RenderComp,
        request: &RenderRequest,
        frames: &mut dyn graph::CompFrames,
        dep: &crate::effect::LayerDependency,
        region: crate::IRect,
    ) -> Result<Option<RenderedFrame>, RenderError> {
        let started = Instant::now();
        let _ = crate::footage::take_footage_failures();
        let depth = self.footage_depth(request);
        let mut resolver = Resolver {
            footage: &mut self.footage,
            depth,
            placeholders: &mut self.placeholders,
            providers: &self.providers,
            warnings: Vec::new(),
            stills: None,
        };
        let Some(graph) = graph::build_layer_image(
            comp,
            request,
            &mut resolver,
            &self.effects,
            Some(frames),
            dep,
            region,
        )?
        else {
            return Ok(None);
        };
        let mut warnings = resolver.warnings;
        warnings.extend(graph.warnings.iter().cloned());
        let plan = Built {
            graph,
            warnings,
            failures: crate::footage::take_footage_failures(),
            build: started.elapsed(),
        };
        Ok(Some(
            self.render(comp, request, Plan::Layer(Box::new(plan)), None, None)?
                .0,
        ))
    }

    /// Plan a preview on a worker with its own evaluator and source tables.
    pub fn prepare_frame(
        &mut self,
        comp: Arc<RenderComp>,
        request: RenderRequest,
        frames: &mut dyn graph::CompFrames,
    ) -> Result<PreparedFrame, RenderError> {
        let plan = self.build_graph(&comp, &request, Some(frames))?;
        Ok(PreparedFrame {
            comp,
            request,
            plan,
        })
    }

    /// Submit a worker's frame on the renderer owning playback's GPU caches.
    pub fn render_prepared_output(
        &mut self,
        frame: PreparedFrame,
        available: Option<OutputTarget>,
    ) -> Result<(RenderedFrame, OutputTarget), RenderError> {
        let output = self.display_output(
            output_params(OutputAlpha::Premultiplied, false),
            None,
            available,
        );
        let (frame, target) = self.render(
            &frame.comp,
            &frame.request,
            Plan::Built(Box::new(frame.plan)),
            Some(output),
            None,
        )?;
        Ok((frame, target.expect("display output requested")))
    }

    fn cache_frame(
        &mut self,
        comp: &RenderComp,
        key: FrameKey,
        hash: u64,
        root: Option<u64>,
        image: &GpuImage,
    ) {
        if let Some(root) = root {
            self.roots.insert(key.clone(), root);
            self.last_frame = Some(key.clone());
        } else {
            self.roots.remove(&key);
        }
        self.frames.insert(
            key,
            image.clone(),
            image.byte_size(),
            comp.dependencies(),
            hash,
        );
        // Keys of frames the cache no longer holds.
        if self.roots.len() > 2 * self.frames.stats().entries + 64 {
            let frames = &self.frames;
            self.roots.retain(|key, _| frames.contains(key));
        }
    }

    /// Draws the frame, again with less at a time where the card had no memory for it: a
    /// texture that could not be made leaves a hole in the picture, or no picture. The
    /// user interface keeps what it shows and asks again.
    fn render(
        &mut self,
        comp: &RenderComp,
        request: &RenderRequest,
        plan: Plan<'_>,
        output: Option<DisplayOutput>,
        shown: Option<u64>,
    ) -> Result<(RenderedFrame, Option<OutputTarget>), RenderError> {
        /// Each time with half of the memory.
        const TRIES: u32 = 4;
        let mut output = output;
        // What is built already is drawn once.
        let (mut frames, mut built) = match plan {
            Plan::Build(frames) => (frames, None),
            built => (None, Some(built)),
        };
        for squeezed in 1..=TRIES {
            self.hold_back()?;
            let failed = bae_gpu::out_of_memory_errors();
            let faults = bae_gpu::Faults::begin();
            let look = output
                .as_ref()
                .map(|o| (o.grid, o.format, o.uniform.clone(), o.color.clone()));
            let once = built.is_some();
            let done = if let Some(built) = built.take() {
                self.render_until_done(comp, request, built, output.take(), shown)
            } else {
                let again = match &mut frames {
                    Some(frames) => Plan::Build(Some(&mut **frames)),
                    None => Plan::Build(None),
                };
                self.render_until_done(comp, request, again, output.take(), shown)
            };
            if bae_gpu::out_of_memory_errors() == failed && !faults.any() {
                if squeezed > 1 {
                    crate::exec::squeeze(0);
                }
                return done;
            }
            tracing::warn!(
                "the graphics card had no memory for {} at {:.3} s (try {squeezed})",
                comp.path,
                comp.time.as_seconds()
            );
            // (What it holds is not free, and would be drawn into again.)
            drop(done);
            self.give_all_back();
            if crate::is_interactive_thread() {
                return Err(RenderError::Unfinished("graphics memory".into()));
            }
            if once {
                break;
            }
            self.gpu.wait_idle()?;
            crate::exec::squeeze(squeezed);
            output = look.map(|(grid, format, uniform, color)| DisplayOutput {
                grid,
                available: None,
                format,
                uniform,
                color,
            });
        }
        crate::exec::squeeze(0);
        Err(no_memory())
    }

    /// Before a frame is drawn: what BAE gave back of the card's memory is free only when
    /// the GPU is done with it. Frames that come faster than it draws them would pile up:
    /// over BAE's limit the next one waits for those before it. Where Windows moved some of
    /// it out of the card, everything kept goes too ([`bae_media::memory::moved_away`]).
    #[cfg_attr(
        not(all(windows, feature = "media")),
        allow(
            clippy::unnecessary_wraps,
            clippy::needless_pass_by_ref_mut,
            clippy::unused_self
        )
    )]
    fn hold_back(&mut self) -> Result<(), RenderError> {
        #[cfg(all(windows, feature = "media"))]
        {
            /// A frame that takes this long is not waited for: another one is as well off.
            const LONGEST: Duration = Duration::from_secs(5);
            if crate::is_interactive_thread() {
                return Ok(());
            }
            if bae_media::memory::moved_away() {
                // (However long that takes: it draws all the while.)
                self.gpu.wait_idle()?;
                self.give_all_back();
                self.gpu.wait_idle()?;
            } else if bae_media::memory::gpu_memory().is_some_and(|m| m.used > m.limit()) {
                let began = Instant::now();
                (self.gpu).wait_until_or_idle(|idle| idle || began.elapsed() > LONGEST)?;
            }
        }
        Ok(())
    }

    /// [`Self::give_all_back`], once the GPU is done with it.
    pub(crate) fn make_room(&mut self) -> Result<(), RenderError> {
        self.gpu.wait_idle()?;
        self.give_all_back();
        self.gpu.wait_idle()?;
        Ok(())
    }

    /// Everything that is only kept for later goes.
    fn give_all_back(&mut self) {
        self.frames.clear();
        self.clear_layers();
        self.mask_buffers.release();
        self.pool.trim();
    }

    /// [`Self::render_once`] until the frame's effects are done
    /// ([`RenderError::Unfinished`]), unless the thread is the user
    /// interface's or nobody waits for the frame any more.
    fn render_until_done(
        &mut self,
        comp: &RenderComp,
        request: &RenderRequest,
        plan: Plan<'_>,
        output: Option<DisplayOutput>,
        shown: Option<u64>,
    ) -> Result<(RenderedFrame, Option<OutputTarget>), RenderError> {
        let Plan::Build(Some(frames)) = plan else {
            return self.render_once(comp, request, plan, output, shown);
        };
        let mut output = output;
        loop {
            // For another turn.
            let look = output
                .as_ref()
                .map(|o| (o.grid, o.format, o.uniform.clone(), o.color.clone()));
            let plan = Plan::Build(Some(&mut *frames));
            let (frame, target) = self.render_once(comp, request, plan, output, shown)?;
            if !self.unfinished
                || crate::is_interactive_thread()
                || crate::effect::frame_wanted().is_some_and(|wanted| !wanted())
            {
                return Ok((frame, target));
            }
            output = look.map(|(grid, format, uniform, color)| DisplayOutput {
                grid,
                available: target,
                format,
                uniform,
                color,
            });
        }
    }

    fn render_once(
        &mut self,
        comp: &RenderComp,
        request: &RenderRequest,
        plan: Plan<'_>,
        output: Option<DisplayOutput>,
        shown: Option<u64>,
    ) -> Result<(RenderedFrame, Option<OutputTarget>), RenderError> {
        self.unfinished = false;
        (self.pipelines).begin_frame(request.purpose == crate::RenderPurpose::Final);
        self.forget_stopped();
        self.follow_gpu_memory();
        let lookup =
            (!matches!(plan, Plan::Layer(_)) && self.frames.stats().budget > 0).then(|| {
                (
                    FrameKey {
                        comp: comp.path.clone(),
                        time: comp.time,
                        request: request.fingerprint(),
                    },
                    self.content_hash(comp),
                )
            });
        if let Some((key, hash)) = &lookup
            && !self.histogram_pending()
            && self.frames.content_hash(key) == Some(*hash)
            && let Some(image) = self.frames.get(key)
        {
            let image = image.clone();
            let output = output.map(|out| self.submit_output(&image, out, false));
            return Ok((
                RenderedFrame {
                    effect_failures: image.failures(),
                    image,
                    comp: comp.path.clone(),
                    time: comp.time,
                    from_cache: true,
                    stats: FrameStats::default(),
                    warnings: Vec::new(),
                    effect_shortages: Vec::new(),
                    footage_failures: Vec::new(),
                    incomplete: false,
                    layer_times: Vec::new(),
                    layer_gpu_times: Vec::new(),
                    content_key: self.roots.get(key).copied(),
                },
                output,
            ));
        }

        let Built {
            graph,
            mut warnings,
            failures: mut footage_failures,
            build,
        } = match plan {
            Plan::Build(frames) => self.build_graph(comp, request, frames)?,
            Plan::Built(graph) | Plan::Layer(graph) => *graph,
        };
        let _ = crate::footage::take_footage_failures();

        let format = self.work_format(request);
        // The UI thread compiles nothing: an incomplete frame until it is there.
        let graph = if self.pipelines.prepare(&graph, format) {
            graph
        } else {
            graph.waiting()
        };
        // Content keys of the graph's nodes: what the layered cache finds,
        // and the frame as drawn.
        let keys =
            (self.layers.is_some() || lookup.is_some()).then(|| self.content_keys(&graph, request));
        let root = keys.as_ref().and_then(|k| k[graph.output.index()]);
        let images = (keys.as_ref()).map(|keys| crate::layer_cache::image_keys(&graph, keys));
        // The probed effect's node, when its histogram is not of this input.
        let probe = self.probe.as_ref().and_then(|(effect, taken)| {
            let node = graph.nodes.iter().position(|n| {
                matches!(&n.kind, crate::graph::NodeKind::Effect(fx) if fx.instance.path == *effect)
            })?;
            let crate::graph::NodeKind::Effect(fx) = &graph.nodes[node].kind else {
                return None;
            };
            let input = keys.as_ref().and_then(|k| k[fx.input.index()]);
            (input.is_none() || *taken != input).then_some((node, input))
        });
        if self.probe.is_some()
            && probe.is_none()
            && !graph.incomplete
            && let Some((_, taken)) = &mut self.probe
            && taken.is_none()
        {
            // Not in this frame (hidden, another comp): nothing to wait for.
            *taken = Some(0);
        }
        // A static frame can survive even when its full-size intermediate
        // layers did not fit in the layer cache. Only the graph's content
        // key knows about effects that advance without parameter changes.
        let cached = |key: &FrameKey, root: u64| {
            if self.roots.get(key) == Some(&root) && self.frames.contains(key) {
                return Some(key.clone());
            }
            let last = self.last_frame.as_ref()?;
            (!graph.time_dependent
                && !graph.incomplete
                && last.comp == key.comp
                && last.request == key.request
                && self.roots.get(last) == Some(&root))
            .then(|| last.clone())
        };
        if let (Some((key, hash)), Some(root)) = (&lookup, root)
            && probe.is_none()
            && let Some(hit) = cached(key, root)
            && let Some(image) = self.frames.get(&hit).cloned()
        {
            if hit == *key {
                self.frames.set_content_hash(key, *hash);
            } else {
                // Keep the new timeline entry and its own invalidation
                // dependencies. Cloning the image shares the GPU texture.
                self.cache_frame(comp, key.clone(), *hash, Some(root), &image);
            }
            let output = output.map(|out| match out.available {
                // The target already shows this picture.
                Some(target) if shown == Some(root) => target,
                _ => self.submit_output(&image, out, false),
            });
            return Ok((
                RenderedFrame {
                    effect_failures: image.failures(),
                    image,
                    comp: comp.path.clone(),
                    time: comp.time,
                    from_cache: true,
                    stats: FrameStats {
                        nodes: graph.nodes.len(),
                        build,
                        ..FrameStats::default()
                    },
                    warnings,
                    effect_shortages: Vec::new(),
                    footage_failures: Vec::new(),
                    incomplete: false,
                    layer_times: Vec::new(),
                    layer_gpu_times: Vec::new(),
                    content_key: Some(root),
                },
                output,
            ));
        }
        if request.format == WorkFormat::Rgba32Float && format != wgpu::TextureFormat::Rgba32Float {
            warnings.push("RGBA32F is not filterable/blendable on this GPU; using RGBA16F".into());
        }
        let encode_start = Instant::now();
        // The mask pages the frame before reused did not fit the GPU memory
        // budget: this renderer's oldest cached frames make room for them.
        let short = std::mem::take(&mut self.mask_buffers.short);
        if short > 0 {
            self.frames.make_room(short);
        }
        let tiles = (self.frames.stats().budget > 0).then(|| crate::exec::TileCache {
            whole_surfaces: request.roi.is_some(),
            frames: &mut self.frames,
            request: RenderRequest {
                roi: None,
                ..*request
            }
            .fingerprint(),
            comp,
        });
        let again = (images.as_deref())
            .map(|keys| crate::layer_cache::read_again(&graph, keys))
            .unwrap_or_default();
        // Failures of this frame's effects only.
        let _ = crate::effect::take_effect_failures();
        let _ = crate::effect::take_effect_shortages();
        let executed = execute(
            &self.gpu,
            &mut self.pipelines,
            &mut self.pool,
            &mut self.draws,
            &mut self.mask_buffers,
            &graph,
            format,
            tiles,
            self.layers
                .as_ref()
                .filter(|_| probe.is_none())
                .zip(images.as_deref())
                .map(|(cache, keys)| crate::layer_cache::LayerLookup {
                    cache,
                    keys,
                    // The frame cache keeps the frame itself.
                    keep_output: lookup.is_none(),
                    only: self.drawn_before.as_ref(),
                    again: &again,
                    overwritten_before: &self.overwritten_before,
                }),
            &mut self.shadow_maps,
            &mut self.submitter,
            crate::exec::Timing {
                cpu: self.layer_times,
                gpu: self.gpu_timer.as_mut(),
                paced: self.paced,
            },
            output,
            probe.and_then(|(node, _)| Some((node, self.probe_pass.ready(self.gpu.device())?))),
        )?;
        let mut effect_failures = crate::effect::take_effect_failures();
        effect_failures.extend(executed.image.failures());
        let effect_shortages = crate::effect::take_effect_shortages();
        footage_failures.extend(crate::footage::take_footage_failures());
        // (What is missing from the frame may be missing from the effect's input.)
        if !graph.incomplete
            && !executed.incomplete
            && let (Some(read), Some((_, input)), Some((effect, taken))) =
                (executed.histogram.clone(), probe, &mut self.probe)
        {
            crate::probe::finish(read, effect.clone(), comp.time, &self.histogram);
            *taken = Some(input.unwrap_or(0));
        }
        if let Some(timer) = &mut self.gpu_timer {
            let period = self.gpu.queue().get_timestamp_period();
            if let Some(times) = timer.collect(self.gpu.device(), period) {
                self.gpu_times = times;
            }
        }
        if let (Some(before), Some(keys)) = (&mut self.drawn_before, &images) {
            before.clear();
            before.extend(keys.iter().flatten());
        }
        self.overwritten_before.clear();
        self.overwritten_before
            .extend(executed.overwritable.iter().copied());
        let encode = encode_start.elapsed();
        self.pool.end_frame();
        self.shadow_maps.end_frame();
        bae_model::cache_memory::next_frame();

        let output = executed.output;
        let image = executed.image;
        let incomplete = graph.incomplete || executed.incomplete;
        self.unfinished = executed.unfinished;
        // The frame is to be found by the key it has from now on.
        let root = match graph.later && !incomplete && root.is_some() {
            true => self.content_key(comp, request, None)?.or(root),
            false => root,
        };
        if !graph.time_dependent
            && !incomplete
            && image.byte_size() <= self.frames.stats().budget
            && let Some((key, hash)) = lookup
        {
            self.cache_frame(comp, key, hash, root, &image);
        }
        // While this frame was recorded: nothing of it is kept.
        self.forget_stopped();
        for w in &warnings {
            tracing::debug!(comp = %comp.path, "{w}");
        }
        Ok((
            RenderedFrame {
                image,
                comp: comp.path.clone(),
                time: comp.time,
                from_cache: false,
                stats: FrameStats {
                    nodes: graph.nodes.len(),
                    draws: graph.draw_count(),
                    effect_texels: graph.effect_texels(),
                    draw_calls: executed.draw_calls,
                    passes: executed.passes,
                    masks_drawn: self.mask_buffers.drawn,
                    masks_reused: self.mask_buffers.reused,
                    mask_bytes_kept: self.mask_buffers.kept_bytes(),
                    build,
                    encode,
                },
                warnings,
                effect_failures,
                effect_shortages,
                footage_failures,
                incomplete,
                layer_times: layer_times(&graph, &executed.node_times),
                layer_gpu_times: self.gpu_times.clone(),
                content_key: root.filter(|_| !incomplete),
            },
            output,
        ))
    }

    /// Serves the `sampleImage` requests waiting in `samples` (expressions of
    /// `comp` or of comps `frames` evaluates): draws each sampled layer in its
    /// layer space at full resolution (its source, or with masks and effects) and
    /// starts reading the sample areas back, without waiting for the GPU.
    /// [`Renderer::poll_samples`] stores the values once they arrive.
    pub fn read_samples(
        &mut self,
        samples: &bae_anim::ImageSamples,
        comp: &RenderComp,
        request: &RenderRequest,
        mut frames: Option<&mut dyn crate::graph::CompFrames>,
    ) -> Result<(), RenderError> {
        use crate::effect::{LayerDependency, LayerStage};
        let mut taken = samples.take_requests();
        if taken.keys.is_empty() {
            return Ok(());
        }
        self.forget_stopped();
        let mut groups: Vec<(LayerDependency, PrimPath, Vec<bae_anim::SampleKey>)> = Vec::new();
        for key in std::mem::take(&mut taken.keys) {
            let stage = if key.post_effect {
                LayerStage::EffectsAndMasks
            } else {
                LayerStage::Source
            };
            match groups.iter_mut().find(|(d, c, _)| {
                d.layer == key.layer && d.time == key.time && d.stage == stage && *c == key.comp
            }) {
                Some((_, _, keys)) => keys.push(key),
                None => groups.push((
                    LayerDependency {
                        layer: key.layer.clone(),
                        time: key.time,
                        stage,
                    },
                    key.comp.clone(),
                    vec![key],
                )),
            }
        }
        let request = RenderRequest {
            resolution: crate::request::Resolution::Full,
            roi: None,
            ..*request
        };
        let format = self.work_format(&request);
        let mut encoder =
            self.gpu
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("bae-render.samples"),
                });
        let mut started = Vec::new();
        let mut failed = None;
        for (dep, comp_path, keys) in groups {
            // Asked for before: more samples of it will follow.
            let source = keys[0].source();
            let whole = taken.whole(&source);
            match self.sample_group(
                comp,
                &request,
                format,
                &mut frames,
                &dep,
                &comp_path,
                (!whole).then(|| crate::sample::region(&keys)),
                &mut encoder,
            ) {
                Ok(Some((readback, image))) => started.push((readback, image, keys, whole)),
                // Nothing to draw (or it failed): transparent black.
                result => {
                    match result {
                        Err(e) => {
                            failed.get_or_insert(e);
                        }
                        Ok(_) if whole => samples.store_image(
                            taken.generation,
                            source,
                            Arc::new(crate::sample::NoPixels),
                        ),
                        Ok(_) => {}
                    }
                    for key in keys {
                        samples.fulfil(taken.generation, key, [0.0; 4]);
                    }
                }
            }
        }
        self.pool.end_frame();
        self.gpu.queue().submit([encoder.finish()]);
        // The images stayed leased until their copies were submitted (the pool
        // could otherwise hand a texture to the next group's draws first).
        for (readback, image, keys, whole) in started {
            self.sample_jobs.push(
                taken.generation,
                readback.map(),
                image.rect,
                keys,
                whole,
                request.depth,
            );
        }
        failed.map_or(Ok(()), Err)
    }

    /// Draws one sampled layer and records the read-back of `region` of it
    /// (`None`: all of it).
    #[allow(clippy::too_many_arguments)]
    fn sample_group(
        &mut self,
        comp: &RenderComp,
        request: &RenderRequest,
        format: wgpu::TextureFormat,
        frames: &mut Option<&mut dyn crate::graph::CompFrames>,
        dep: &crate::effect::LayerDependency,
        comp_path: &PrimPath,
        region: Option<crate::geom::IRect>,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Result<Option<(bae_gpu::transfer::TextureReadback, GpuImage)>, RenderError> {
        {
            let owned;
            let at = match crate::sample::find_comp(comp, comp_path, dep.time, &dep.layer) {
                Some(c) => Some(c),
                None => match reborrow(frames) {
                    Some(f) => {
                        owned = f.comp_at(comp_path, dep.time)?;
                        owned.as_ref()
                    }
                    None => None,
                },
            };
            let graph = match at {
                Some(at) => {
                    let depth = self.footage_depth(request);
                    let mut resolver = Resolver {
                        footage: &mut self.footage,
                        depth,
                        placeholders: &mut self.placeholders,
                        providers: &self.providers,
                        warnings: Vec::new(),
                        stills: None,
                    };
                    graph::build_sampled_image(
                        at,
                        request,
                        &mut resolver,
                        &self.effects,
                        reborrow(frames),
                        dep,
                        region,
                    )?
                }
                None => None,
            };
            let Some(graph) = graph else {
                return Ok(None);
            };
            let image = execute(
                &self.gpu,
                &mut self.pipelines,
                &mut self.pool,
                &mut self.draws,
                &mut self.mask_buffers,
                &graph,
                format,
                None,
                None,
                &mut self.shadow_maps,
                &mut self.submitter,
                crate::exec::Timing {
                    cpu: false,
                    gpu: None,
                    paced: false,
                },
                None,
                None,
            )?
            .image;
            let [w, h] = image.texel_size();
            let readback = bae_gpu::transfer::TextureReadback::record(
                &self.gpu,
                encoder,
                &image.texture,
                bae_gpu::transfer::TextureRegion {
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                },
            )?;
            Ok(Some((readback, image)))
        }
    }

    /// Stores the `sampleImage` values whose read-back finished, without
    /// blocking. True when any arrived (evaluate the comp again to use them).
    pub fn poll_samples(&mut self, samples: &bae_anim::ImageSamples) -> bool {
        if self.sample_jobs.is_empty() {
            return false;
        }
        self.gpu.poll();
        self.sample_jobs.finish(samples)
    }

    /// Waits for every `sampleImage` read-back (export, tests).
    pub fn wait_samples(&mut self, samples: &bae_anim::ImageSamples) -> Result<(), RenderError> {
        self.sample_jobs.wait(&self.gpu, samples)
    }

    /// Blocks until the GPU has finished all submitted work.
    pub fn wait_idle(&self) -> Result<(), RenderError> {
        Ok(self.gpu.wait_idle()?)
    }

    /// Converts a frame to 8-bit RGBA on the GPU and reads it back (blocking).
    pub fn read_rgba8(
        &mut self,
        frame: &RenderedFrame,
        alpha: OutputAlpha,
    ) -> Result<ImageData, RenderError> {
        let available = self.readback_target.take();
        let faults = bae_gpu::Faults::begin();
        let target = self.output_texture(frame, alpha, available);
        let pixels = bae_gpu::transfer::read_texture(&self.gpu, target.view().texture());
        if faults.any() {
            return Err(no_memory());
        }
        self.readback_target = Some(target);
        Ok(pixels?)
    }

    /// Viewer display colour management (AE's Use Display Color Management,
    /// Simulate Output): buffer values → what the display shows, applied by
    /// the viewer conversions ([`Self::output_texture_display`],
    /// [`Self::render_frame_output`]) on RGB views; `None` (or an identity)
    /// shows the values as they are. Exports and read-backs never apply it.
    /// Viewer output in the display's extended range (Preferences ▸ Video ▸
    /// Enable HDR Previews): display targets become Rgba16Float and keep
    /// values above 1 (the display transform then ends in the surface's
    /// extended space). Exports and read-backs are not affected.
    pub fn set_extended_output(&mut self, on: bool) {
        if self.extended == on {
            return;
        }
        self.extended = on;
        // Prepared for the other target format.
        if let Some(state) = &mut self.display_color {
            state.prepared = None;
        }
    }

    pub fn set_display_transform(&mut self, transform: Option<&bae_color::ColorTransform>) {
        let transform = transform.filter(|t| !t.is_identity());
        let hash = transform.map(|t| t.content_hash());
        if self.display_color.as_ref().map(|s| s.hash) == hash {
            return;
        }
        self.display_color = transform.map(|t| DisplayColorState {
            hash: t.content_hash(),
            transform: t.clone(),
            prepared: None,
        });
    }

    /// Converts to RGBA8. Return the display target here only after its consumers have released it.
    pub fn output_texture(
        &mut self,
        frame: &RenderedFrame,
        alpha: OutputAlpha,
        available: Option<OutputTarget>,
    ) -> OutputTarget {
        self.output_texture_display(frame, alpha, Display::default(), available)
    }

    /// [`Renderer::output_texture`] as a viewer shows it ([`Display`]). When
    /// the frame is incomplete, `available` comes back untouched.
    pub fn output_texture_display(
        &mut self,
        frame: &RenderedFrame,
        alpha: OutputAlpha,
        display: Display,
        available: Option<OutputTarget>,
    ) -> OutputTarget {
        self.output_texture_on_grid(frame, alpha, display, None, available)
    }

    /// Convert the square-texel working surface onto an optional, independently
    /// sampled X/Y display grid. Integrate premultiplied pixels before applying
    /// the viewer's exposure, channel and colour transform.
    pub fn output_texture_on_grid(
        &mut self,
        frame: &RenderedFrame,
        alpha: OutputAlpha,
        display: Display,
        grid: Option<DisplayGrid>,
        available: Option<OutputTarget>,
    ) -> OutputTarget {
        let mut params = output_params_display(alpha, false, display);
        if let Some(g) = grid {
            let src = &frame.image;
            let scale = src.pixel_scale;
            let sampling = [
                f64::from(g.steps[0]) / scale,
                f64::from(g.steps[1]) / scale,
                (f64::from(g.rect.x0) - f64::from(src.rect.x0)) / scale,
                (f64::from(g.rect.y0) - f64::from(src.rect.y0)) / scale,
            ]
            .map(|n| n as f32);
            params[48..64].copy_from_slice(bytemuck::cast_slice(&sampling));
            params[40..48].copy_from_slice(bytemuck::cast_slice(&src.texel_size()));
        }
        let out = self.display_output(params, grid, available);
        self.submit_output(&frame.image, out, frame.incomplete)
    }

    fn submit_output(
        &mut self,
        image: &GpuImage,
        output: DisplayOutput,
        incomplete: bool,
    ) -> OutputTarget {
        let device = self.gpu.device();
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("bae-render.output"),
        });
        let target = output.record(device, &mut self.pipelines, &mut encoder, image, incomplete);
        self.gpu.queue().submit([encoder.finish()]);
        target
    }

    fn display_output(
        &mut self,
        mut params: [u8; OUTPUT_PARAMS_SIZE as usize],
        grid: Option<DisplayGrid>,
        available: Option<OutputTarget>,
    ) -> DisplayOutput {
        let format = if self.extended {
            // Keep colour outside [0, alpha] (`output.wgsl` mode.y).
            params[20..24].copy_from_slice(&1u32.to_ne_bytes());
            wgpu::TextureFormat::Rgba16Float
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let device = self.gpu.device();
        let (previous, uniform) = self.output_uniform.get_or_insert_with(|| {
            use bae_gpu::BufferInit as _;
            (
                params,
                device.buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("bae-render.output"),
                    contents: &params,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                }),
            )
        });
        if *previous != params {
            self.gpu.queue().write_buffer(uniform, 0, &params);
            *previous = params;
        }
        // Display colour management (its pipeline may still compile: the
        // frame is shown unconverted until then).
        let color = match &mut self.display_color {
            Some(state) => {
                if state.prepared.is_none() {
                    state.prepared = self
                        .pipelines
                        .display_color()
                        .prepare(
                            device,
                            self.gpu.queue(),
                            &self.pipelines.output_layout,
                            &state.transform,
                            format,
                        )
                        .map(Arc::new);
                }
                state.prepared.clone()
            }
            None => None,
        };
        DisplayOutput {
            grid,
            available,
            format,
            uniform: uniform.clone(),
            color,
        }
    }

    /// Records the output conversion of `frame` into `target` (a `format`
    /// render target at least the frame's texel size) with the parameters in
    /// `uniform` ([`output_params`]). Export uses this with reused targets.
    pub(crate) fn record_output(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        image: &GpuImage,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        uniform: &wgpu::Buffer,
    ) {
        crate::exec::record_output_pass(
            self.gpu.device(),
            &mut self.pipelines,
            encoder,
            image,
            target,
            format,
            uniform,
            None,
        );
    }
}

/// Node times added up per top-level layer, in drawing order.
fn layer_times(graph: &RenderGraph, times: &[Duration]) -> Vec<(PrimPath, Duration)> {
    let mut out: Vec<(PrimPath, Duration)> = Vec::new();
    for (owner, time) in graph.owners.iter().zip(times) {
        let Some(layer) = owner else { continue };
        match out.iter_mut().find(|(l, _)| l == layer) {
            Some((_, total)) => *total += *time,
            None => out.push((layer.clone(), *time)),
        }
    }
    out
}
