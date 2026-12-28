//! Layer sources: the one interface through which pixels enter a comp.
//!
//! Footage (08, `bae-media`), vector shapes and text (05) and plugin generators
//! all implement [`LayerSource`]. A source renders (or hands over) a GPU image
//! of its layer-space pixels for a requested region; the compositor transforms,
//! masks, mattes and blends it. Solid layers and nested comps are handled inside
//! the render graph and do not go through this trait.
//!
//! [`SourceProvider`]s turn [`CustomContent`] (evaluated, provider-specific data
//! carried by a [`crate::RenderLayer`]) into sources. Built-in and plugin
//! providers register the same way.

use std::fmt;
use std::sync::Arc;

use bae_gpu::{GpuContext, wgpu};
use bae_model::{PrimPath, Time};
use rustc_hash::FxHashMap;

use crate::effect::{LayerDependency, MaskSelect};
use crate::error::RenderError;
use crate::geom::IRect;
use crate::input::CustomContent;

/// Layers with [`crate::RenderError::TooManyShapes`].
#[derive(Default)]
struct Undrawn {
    known: std::collections::BTreeMap<PrimPath, Told>,
    /// Those the window has not told yet ([`undrawn_layer`]).
    untold: std::collections::BTreeSet<PrimPath>,
}

struct Told {
    /// What the layer was a picture of.
    content: u64,
    at: std::time::Instant,
    /// When a frame last went without it.
    missed: std::time::Instant,
}

static UNDRAWN: std::sync::Mutex<Option<Undrawn>> = std::sync::Mutex::new(None);
/// A layer edited or played is told of so often at most.
const TOLD_AGAIN: std::time::Duration = std::time::Duration::from_secs(5);

impl Undrawn {
    /// Whether to tell of `layer`: not of each frame while it plays, but once more when it was
    /// edited, or comes up again later (in another project too).
    fn tell(&mut self, layer: &PrimPath, content: u64, now: std::time::Instant) -> bool {
        let long = |since| now.duration_since(since) > TOLD_AGAIN;
        if let Some(told) = self.known.get_mut(layer) {
            let again = long(told.missed) || (told.content != content && long(told.at));
            told.missed = now;
            if !again {
                return false;
            }
        }
        let (at, missed) = (now, now);
        let told = Told {
            content,
            at,
            missed,
        };
        self.known.insert(layer.clone(), told);
        self.untold.insert(layer.clone());
        true
    }
}

/// `layer` is not in the frame this thread renders, as it has too many shapes (`content`: which
/// ones): the log says so, and the window with [`undrawn_layer`]. (An export says it of each
/// frame: [`GpuImage::missing`].)
pub(crate) fn too_many_shapes(layer: &PrimPath, content: u64) {
    let mut undrawn = UNDRAWN.lock().unwrap_or_else(|e| e.into_inner());
    let undrawn = undrawn.get_or_insert_default();
    if undrawn.tell(layer, content, std::time::Instant::now()) {
        tracing::error!("{layer} is not drawn: {}", crate::error::TOO_MANY_SHAPES);
    }
}

/// A layer to tell the user of: it could not be drawn, as it has too many shapes.
pub fn undrawn_layer() -> Option<PrimPath> {
    let mut undrawn = UNDRAWN.lock().unwrap_or_else(|e| e.into_inner());
    undrawn.as_mut()?.untold.pop_first()
}

/// Alpha representation of a [`GpuImage`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ImageAlpha {
    /// Colour premultiplied by alpha (all working buffers).
    #[default]
    Premultiplied,
    /// Straight colour; the compositor premultiplies when sampling.
    Straight,
    /// Alpha is ignored (treated as 1).
    Opaque,
}

/// A texture on the shared device and the pixel rectangle it represents.
///
/// `rect` is in pixels of the image's own space (layer space for sources, comp
/// space for composites). Texel `(0, 0)` starts at pixel `(rect.x0, rect.y0)` and
/// every texel is `pixel_scale` pixels wide (1 at full resolution, 2 at half, 0.25
/// for a vector layer rasterized at 4× density), so the image has
/// [`GpuImage::texel_size`] texels. The texture may be larger (pooled textures are
/// bucketed); only those texels are defined.
#[derive(Clone, Debug)]
pub struct GpuImage {
    /// Content identity of the producing render node, independent of the texture pool.
    pub(crate) content_key: Option<u64>,
    /// Original channel planes of a decoded footage source.
    pub channels: Option<Arc<bae_gpu::channels::FootageChannels>>,
    /// The texture (needs `TEXTURE_BINDING`).
    pub texture: wgpu::Texture,
    /// A view of the texture.
    pub view: wgpu::TextureView,
    /// Covered region, in pixels of the image's space.
    pub rect: IRect,
    /// Alpha representation.
    pub alpha: ImageAlpha,
    /// Space pixels per texel (1 at full resolution, 2 at half …).
    pub pixel_scale: f64,
    /// Where texel `(0, 0)` of the image is in its texture: a part of a
    /// texture shared with other images ([`GpuImage::part`], e.g. a raster of
    /// a frame's vector atlas), `[0, 0]` otherwise. Only composites read
    /// parts; the executor gives every other reader, and the layer cache, an
    /// image of its own.
    pub origin: [u32; 2],
    /// A part of a shared texture (its bytes are its own texels).
    part: bool,
    /// Its view is made for this frame only ([`GpuImage::for_one_frame`]).
    pub(crate) once: bool,
    /// Pool lease: the pooled texture is reused once every clone is dropped.
    _lease: Option<Arc<()>>,
    /// A picture as it is kept while its layer shows: with 8 bits per channel, maybe
    /// straight, and no more than this part of it, around which it is transparent
    /// (`rect` is all of it). Only composites read one, and the executor, which
    /// gives an effect the whole picture ([`Reader`]).
    #[cfg_attr(not(feature = "media"), allow(dead_code))]
    pub(crate) kept: Option<IRect>,
    /// Layers missing in it, as they have too many shapes to be drawn: every frame it is used
    /// for says so, from a cache too.
    pub(crate) missing: Option<Arc<[PrimPath]>>,
}

/// Who reads what a source renders ([`EncodeContext::reader`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Reader {
    /// Anybody: they get all of the picture in the working format.
    #[default]
    Any,
    /// Composites alone: they draw it from what is kept.
    Composites,
    /// One effect, as its input: it gets all of the picture in the working format,
    /// but not before its turn comes (the executor sees to that).
    Effect,
}

impl GpuImage {
    /// [`GpuImage::missing`] as what a frame says of effects it was drawn without.
    pub(crate) fn failures(&self) -> Vec<crate::effect::EffectFailure> {
        let failure = |layer: &PrimPath| crate::effect::EffectFailure {
            effect: layer.as_str().to_owned(),
            message: crate::error::TOO_MANY_SHAPES.to_owned(),
        };
        self.missing
            .iter()
            .flat_map(|m| m.iter())
            .map(failure)
            .collect()
    }

    /// Whether nothing but this image (and the pool) has its pooled texture.
    pub(crate) fn is_sole(&self) -> bool {
        let holders = self._lease.as_ref().map(Arc::strong_count);
        holders == Some(2)
    }

    /// Wraps a whole texture covering `[0, w) × [0, h)` at scale 1.
    pub fn from_texture(texture: wgpu::Texture, alpha: ImageAlpha) -> Self {
        let rect = IRect::from_size(texture.width(), texture.height());
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self::new(texture, view, rect, alpha, 1.0)
    }

    /// An image from its parts.
    pub fn new(
        texture: wgpu::Texture,
        view: wgpu::TextureView,
        rect: IRect,
        alpha: ImageAlpha,
        pixel_scale: f64,
    ) -> Self {
        Self {
            texture,
            content_key: None,
            view,
            rect,
            alpha,
            pixel_scale,
            origin: [0, 0],
            part: false,
            once: false,
            _lease: None,
            channels: None,
            kept: None,
            missing: None,
        }
    }

    /// The next frame gets another view, if not another texture: what the renderer
    /// remembers by the view (bind groups) goes with the image. It would only hold the
    /// texture: of the last two frames, all their footage.
    pub(crate) fn for_one_frame(mut self) -> Self {
        self.once = true;
        self
    }

    /// The part of this image's texture from texel `origin` on, holding `rect`
    /// at `pixel_scale` (the texture and its pool lease are shared).
    pub fn part(&self, origin: [u32; 2], rect: IRect, pixel_scale: f64) -> GpuImage {
        GpuImage {
            content_key: None,
            channels: None,
            rect,
            pixel_scale,
            origin,
            part: true,
            ..self.clone()
        }
    }

    /// Whether this is a part of a shared texture ([`GpuImage::part`]).
    pub fn is_part(&self) -> bool {
        self.part
    }

    pub(crate) fn pooled(
        texture: wgpu::Texture,
        view: wgpu::TextureView,
        rect: IRect,
        alpha: ImageAlpha,
        pixel_scale: f64,
        lease: Arc<()>,
    ) -> Self {
        Self {
            _lease: Some(lease),
            ..Self::new(texture, view, rect, alpha, pixel_scale)
        }
    }

    /// Stable identity for derived surfaces. Untracked external textures have no key.
    pub fn content_key(&self) -> Option<u64> {
        use std::hash::BuildHasher;
        Some(rustc_hash::FxBuildHasher.hash_one((
            self.content_key?,
            self.rect,
            self.pixel_scale.to_bits(),
            self.alpha,
        )))
    }

    /// Identify a derived image by the operation, its input content and all parameters.
    pub fn with_content_key(mut self, key: u64) -> Self {
        self.content_key = Some(key);
        self
    }

    /// Texels that hold the image: `rect` divided by `pixel_scale`, rounded up.
    pub fn texel_size(&self) -> [u32; 2] {
        texels_for(self.rect, self.pixel_scale)
    }

    /// Texture size in texels (may exceed [`GpuImage::texel_size`]).
    pub fn texture_size(&self) -> [u32; 2] {
        [self.texture.width(), self.texture.height()]
    }

    /// GPU bytes of the texture (of the image's own texels for a part of a
    /// shared texture).
    pub fn byte_size(&self) -> u64 {
        let bpp = self.texture.format().block_copy_size(None).unwrap_or(8);
        let [w, h] = if self.part {
            self.texel_size()
        } else {
            self.texture_size()
        };
        u64::from(w) * u64::from(h) * u64::from(bpp)
    }
}

/// Texels needed to cover `rect` (pixels) at `pixel_scale` pixels per texel.
pub fn texels_for(rect: IRect, pixel_scale: f64) -> [u32; 2] {
    let s = if pixel_scale.is_finite() && pixel_scale > 0.0 {
        pixel_scale
    } else {
        1.0
    };
    // A tiny epsilon keeps exact multiples (1080 / 2) from rounding up.
    let n = |v: u32| ((f64::from(v) / s) - 1e-9).ceil().max(0.0) as u32;
    [n(rect.width()), n(rect.height())]
}

/// What a source is asked to produce.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SourceRequest {
    /// Needed region in layer pixels (already clipped to the source bounds).
    pub roi: IRect,
    /// Wanted density in texels per layer pixel: the layer's on-screen
    /// magnification (preview resolution × scale through transform and parents),
    /// so vector/text sources can rasterize at their final size (AE's continuous
    /// rasterization). Raster sources (footage) may ignore it and return their
    /// native resolution; the compositor resamples whatever comes back.
    pub scale: f64,
    /// Time inside the source (footage time, layer time for generators).
    pub time: Time,
}

/// GPU access for sources and effects while a frame is being encoded.
pub struct EncodeContext<'a> {
    /// The shared GPU context.
    pub gpu: &'a Arc<GpuContext>,
    /// The frame's command encoder (work is submitted with the frame):
    /// reached through [`Self::encoder`], which ends the open compute pass.
    pub(crate) encoder: &'a mut wgpu::CommandEncoder,
    /// Working texture format.
    pub format: wgpu::TextureFormat,
    pub(crate) allocator: &'a mut dyn ImageAllocator,
    pub(crate) intermediates: Option<crate::cache::IntermediateImages<'a>>,
    pub(crate) effect_inputs: &'a [(LayerDependency, GpuImage)],
    /// Per effect input: the effect may overwrite it
    /// ([`Self::writable_effect_layer`]); empty when none may be.
    pub(crate) writable_inputs: &'a [bool],
    pub(crate) effect_masks: &'a [(MaskSelect, GpuImage)],
    /// The compute pass open on `encoder` ([`Self::compute_pass`]).
    pub(crate) compute: Option<wgpu::ComputePass<'static>>,
    /// Parts of the frame recorded before `encoder` that may still be on their
    /// way to the queue.
    pub(crate) before: Option<&'a crate::exec::submitter::Submitter>,
    /// See [`Self::late`].
    pub(crate) late: bool,
    /// Who reads the source that renders.
    pub(crate) reader: Reader,
}

impl EncodeContext<'_> {
    /// A compute pass open on the frame's encoder, shared by the dispatches
    /// that follow one another: each pass costs a command buffer of its own
    /// on some backends (Metal), more than the dispatches in it. Everything
    /// that hands out the encoder for other work (a copy, a render pass, a
    /// submission) ends it first ([`Self::encoder`], [`Self::replace_encoder`]);
    /// dropping the context ends it too.
    pub fn compute_pass(&mut self) -> &mut wgpu::ComputePass<'static> {
        let encoder = &mut *self.encoder;
        self.compute.get_or_insert_with(|| {
            encoder
                .begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("bae-render.effect"),
                    timestamp_writes: None,
                })
                .forget_lifetime()
        })
    }

    /// Ends the open compute pass: what is recorded next comes after
    /// everything dispatched so far.
    pub fn end_compute_pass(&mut self) {
        self.compute = None;
    }

    /// The frame's command encoder, for anything but dispatches (copies,
    /// render passes): ends the open compute pass first, so what it records
    /// comes after every dispatch before it.
    pub fn encoder(&mut self) -> &mut wgpu::CommandEncoder {
        self.end_compute_pass();
        self.encoder
    }

    /// Puts `fresh` in place of the frame's encoder and returns the one with
    /// the work so far (to submit it mid-frame: everything recorded before it
    /// is on the queue then), the open compute pass ended.
    pub fn replace_encoder(&mut self, fresh: wgpu::CommandEncoder) -> wgpu::CommandEncoder {
        self.end_compute_pass();
        if let Some(before) = self.before
            && let Err(lost) = before.wait()
        {
            tracing::warn!("a part of the frame was not drawn: {lost}");
        }
        self.gpu.flush_writes();
        std::mem::replace(self.encoder, fresh)
    }

    /// Submits the work so far and goes on in a new encoder.
    pub fn flush(&mut self) {
        let fresh = self
            .gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("bae-render.flush"),
            });
        let done = self.replace_encoder(fresh);
        self.gpu.queue().submit([done.finish()]);
    }

    /// [`Self::flush`] of one part of long work: when several parts are on the
    /// queue already, waits for one (not on the UI thread).
    pub fn flush_part(&mut self, pace: &bae_gpu::Pace) -> Result<(), RenderError> {
        self.flush();
        pace.submitted(self.gpu);
        if crate::is_interactive_thread() {
            return Ok(());
        }
        pace.wait(self.gpu)
            .map_err(|e| RenderError::Other(e.to_string()))
    }

    /// A context over the same encoder and pool with other effect inputs
    /// (an effect run inside a source), the open compute pass ended.
    pub(crate) fn nested<'b>(
        &'b mut self,
        effect_inputs: &'b [(LayerDependency, GpuImage)],
        effect_masks: &'b [(MaskSelect, GpuImage)],
    ) -> EncodeContext<'b> {
        self.end_compute_pass();
        EncodeContext {
            gpu: self.gpu,
            encoder: self.encoder,
            format: self.format,
            allocator: self.allocator,
            intermediates: None,
            effect_inputs,
            writable_inputs: &[],
            effect_masks,
            compute: None,
            before: self.before,
            late: self.late,
            reader: Reader::Any,
        }
    }

    /// `render` with a source whose image others than its reader read first.
    pub(crate) fn for_anybody<R>(&mut self, render: impl FnOnce(&mut Self) -> R) -> R {
        let reader = std::mem::take(&mut self.reader);
        let result = render(self);
        self.reader = reader;
        result
    }

    /// Whether something the effect reads is not what it will be: a file still
    /// being opened, a pipeline still compiling on the user interface's
    /// thread. The frame is drawn again, so the effect must not keep what it
    /// makes of it.
    pub fn late(&self) -> bool {
        self.late
    }

    /// Reads a derived GPU surface previously encoded for these inputs.
    pub fn cached_image(&mut self, key: crate::FrameKey) -> Option<GpuImage> {
        self.intermediates.as_mut()?.get(key)
    }

    /// Publishes the surface only if this frame is complete and submitted.
    pub fn remember_image(&mut self, key: crate::FrameKey, image: GpuImage) {
        if let Some(cache) = &mut self.intermediates {
            cache.store(key, image);
        }
    }
    /// The first image of `layer` the current effect requested
    /// ([`crate::Effect::layer_dependencies`]). `None` when the layer has no
    /// pixels then (outside its in / out points, missing footage).
    pub fn effect_input(&self, layer: &PrimPath) -> Option<&GpuImage> {
        self.effect_inputs
            .iter()
            .find(|(d, _)| d.layer == *layer)
            .map(|(_, image)| image)
    }

    /// The image of exactly `dependency` (layer, time and stage).
    pub fn effect_layer(&self, dependency: &LayerDependency) -> Option<&GpuImage> {
        self.effect_inputs
            .iter()
            .find(|(d, _)| d == dependency)
            .map(|(_, image)| image)
    }

    /// For a transition: the picture that comes ([`crate::EffectParams::transition`]); `None`
    /// where there is none.
    pub fn transition_other(&self) -> Option<&GpuImage> {
        self.effect_layer(&LayerDependency::comes())
    }

    /// The image of exactly `dependency` when the effect may overwrite it: the
    /// frame drew it for this effect alone (no other node reads it, no cache
    /// keeps it, it is not the frame's output) into a texture of its own. The
    /// effect may write into its texels and return it as its output, which
    /// saves a copy of a large image it changes only in part (a layer style
    /// over the composite below it). `None` otherwise: read it through
    /// [`Self::effect_layer`] and leave it as it is.
    pub fn writable_effect_layer(&self, dependency: &LayerDependency) -> Option<&GpuImage> {
        self.effect_inputs
            .iter()
            .zip(self.writable_inputs)
            .find(|((d, _), writable)| **writable && d == dependency)
            .map(|((_, image), _)| image)
    }

    /// The coverage image (alpha) of `masks` of the effect's layer
    /// ([`crate::Effect::mask_dependencies`]).
    pub fn effect_mask(&self, masks: &MaskSelect) -> Option<&GpuImage> {
        self.effect_masks
            .iter()
            .find(|(m, _)| m == masks)
            .map(|(_, image)| image)
    }

    /// A working-format image covering `rect` (pixels of its space) at
    /// `pixel_scale` pixels per texel, usable as a render attachment and storage
    /// texture. Its contents are undefined (clear
    /// or overwrite all of `rect`). The texture comes from the renderer's pool
    /// and returns there when every clone of the image is dropped.
    pub fn allocate(&mut self, rect: IRect, pixel_scale: f64) -> Result<GpuImage, RenderError> {
        self.allocate_format(rect, pixel_scale, self.format)
    }

    /// A pooled intermediate with the attachment format required by the effect.
    pub fn allocate_format(
        &mut self,
        rect: IRect,
        pixel_scale: f64,
        format: wgpu::TextureFormat,
    ) -> Result<GpuImage, RenderError> {
        self.allocator.allocate(rect, pixel_scale, format)
    }

    /// [`Self::allocate_format`] for an image that render passes alone write:
    /// no storage texture, which Apple's GPUs then keep compressed.
    pub fn allocate_drawn(
        &mut self,
        rect: IRect,
        pixel_scale: f64,
        format: wgpu::TextureFormat,
    ) -> Result<GpuImage, RenderError> {
        self.allocator.allocate_drawn(rect, pixel_scale, format)
    }
}

impl fmt::Debug for EncodeContext<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EncodeContext")
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

/// Hands out pooled working images (implemented by the renderer).
pub(crate) trait ImageAllocator {
    fn allocate(
        &mut self,
        rect: IRect,
        pixel_scale: f64,
        format: wgpu::TextureFormat,
    ) -> Result<GpuImage, RenderError>;
    /// One that is only drawn into.
    fn allocate_drawn(
        &mut self,
        rect: IRect,
        pixel_scale: f64,
        format: wgpu::TextureFormat,
    ) -> Result<GpuImage, RenderError>;
}

/// Where a picture has anything ([`LayerSource::ink`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    /// Maybe everywhere.
    Unknown,
    /// Known once it was drawn.
    Later,
    /// Nothing is outside of this, in layer pixels, neither alpha nor colour.
    Within(IRect),
}

/// Pixels of a layer (footage, shapes, text, generators).
pub trait LayerSource: Send + Sync {
    /// Layer-space size in pixels: the source covers `[0, w) × [0, h)`.
    fn size(&self) -> [u32; 2];

    /// Layer-space pixel bounds of the content. Defaults to `[0, w) × [0, h)`
    /// from [`size`](Self::size). Vector sources (shape and text layers, 05) are
    /// drawn around the layer origin and report bounds that may start at negative
    /// coordinates; requests and returned images use the same layer pixels.
    fn bounds(&self) -> IRect {
        let [w, h] = self.size();
        IRect::from_size(w, h)
    }

    /// The box the layer's effects get once it is placed by `matrix`
    /// (`[a, b, c, d, e, f]`, as [`Self::placed`]). A filter repeating the edge
    /// repeats what is there and draws nothing beyond. For text and shapes it
    /// is what AE's `sourceRectAtTime` with extents measures (AE 26.2.1),
    /// without the guard band of [`Self::bounds`].
    fn effect_box(&self, matrix: [f64; 6]) -> crate::Rect {
        let matrix = glam::DAffine2::from_cols_array(&matrix);
        self.bounds().to_rect().transformed_bounds(&matrix)
    }

    /// Hash of everything that affects the pixels at `time` (cache key part).
    fn content_hash(&self, time: Time) -> u64;

    /// A continuous source may rasterize its outlines directly in composition
    /// coordinates. `bounds` encloses the placed source on the preview grid.
    fn placed(&self, _transform: [f64; 6], _bounds: IRect) -> Option<Arc<dyn LayerSource>> {
        None
    }

    /// Frame rate of a time-based source (footage), for frame blending; `None`
    /// for stills and generated content.
    fn frame_rate(&self) -> Option<bae_model::FrameRate> {
        None
    }

    /// Every pixel within [`size`](Self::size) has an alpha of 1, at any time.
    fn opaque(&self) -> bool {
        false
    }

    /// Where the picture `request` asks for has anything. The answer may change once, from
    /// [`Ink::Later`]. Default: not known.
    fn ink(&self, request: &SourceRequest) -> Ink {
        let _ = request;
        Ink::Unknown
    }

    /// Produces an image covering at least `request.roi`. Implementations either
    /// return a texture they own (decoded footage: zero copy) or draw into an
    /// image from [`EncodeContext::allocate`].
    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        request: &SourceRequest,
    ) -> Result<GpuImage, RenderError>;

    /// What it draws is as its file was before: the frame is drawn again until the file can be
    /// read as it is now, and not kept.
    fn unfinished(&self) -> bool {
        false
    }

    /// Whether [`render`](Self::render) takes a texture from the frame's pool
    /// for each image, instead of handing out one it keeps or that was drawn
    /// with the frame's batch (what a frame will take is worked out before it
    /// is drawn).
    fn takes_texture(&self) -> bool {
        false
    }

    /// The size of that texture, if it is of the whole source whatever part is asked for.
    fn whole_texture(&self, request: &SourceRequest) -> Option<[u32; 2]> {
        let _ = request;
        None
    }

    /// What is the same for all requests that take the same such texture: the layers of a
    /// frame that show it share one. A hundred layers of one 4K picture in a project of 32
    /// bits with a working space took 13 GB, one for each.
    fn shared_as(&self, request: &SourceRequest) -> Option<u64> {
        let _ = request;
        None
    }

    /// Whether an effect that reads its image takes a texture for all of it
    /// ([`GpuImage::kept`]), as long as it draws.
    fn hands_out_kept(&self) -> bool {
        false
    }

    /// Bytes of the image [`render`](Self::render) hands out that nothing keeps: made
    /// for this frame, and gone once it was drawn with. Asked after
    /// [`batch`](Self::batch).
    fn loose_bytes(&self, request: &SourceRequest) -> u64 {
        let _ = request;
        0
    }

    /// `request` will be rendered shortly: a source that waits for something
    /// (a video decoder) may start on it in the background, so the sources
    /// of one frame wait in parallel. Called for every source of a frame
    /// before the first is rendered; must return at once.
    fn prefetch(&self, request: &SourceRequest) {
        let _ = request;
    }

    /// Hands `request`'s work to a batch the frame's sources share, done in
    /// one go before the first source renders (vector sources rasterize
    /// together in one pass); `render` then finds it done. Called after
    /// [`prefetch`](Self::prefetch) for every source the frame needs.
    fn batch(&self, batches: &mut FrameBatches, request: &SourceRequest) {
        let _ = (batches, request);
    }

    /// The frame does not draw `request`, but one within a second draws what
    /// follows it: a video goes on being decoded, so that it need not be
    /// looked up in its file then. Called like [`batch`](Self::batch), after
    /// it. Default: nothing to keep ready.
    fn keep_ready(&self, batches: &mut FrameBatches, request: &SourceRequest) {
        let _ = (batches, request);
    }
}

/// Work several sources of one frame share ([`LayerSource::batch`]).
pub trait FrameBatch: std::any::Any {
    /// What was added is one group: drawn the same whatever else there is in the frame.
    /// Default: it is anyway.
    fn end_group(&mut self) {}

    /// Does the batched work (before the frame's sources render).
    fn flush(&mut self, target: &mut BatchTarget<'_>);
}

/// What a frame's batches render with: its GPU context and the renderer's
/// texture pool.
pub struct BatchTarget<'a> {
    gpu: &'a Arc<GpuContext>,
    pool: &'a mut crate::pool::TexturePool,
}

impl BatchTarget<'_> {
    /// The context the frame renders on.
    pub fn gpu(&self) -> &Arc<GpuContext> {
        self.gpu
    }

    /// An image of `rect` at `pixel_scale` on a texture of at least `texels`
    /// from the renderer's pool (storage, render target, sampling and copy
    /// access; contents undefined). The texture goes back to the pool once
    /// every clone of the image is dropped, so the next frames reuse it.
    pub fn allocate(
        &mut self,
        format: wgpu::TextureFormat,
        rect: IRect,
        pixel_scale: f64,
        texels: [u32; 2],
    ) -> Result<GpuImage, RenderError> {
        self.pool
            .acquire_texels(self.gpu.device(), format, rect, pixel_scale, texels)
    }
}

/// The batches of one frame on one GPU context, one of each type.
pub struct FrameBatches {
    gpu: Arc<GpuContext>,
    batches: Vec<Box<dyn FrameBatch>>,
}

impl FrameBatches {
    pub(crate) fn new(gpu: Arc<GpuContext>) -> Self {
        Self {
            gpu,
            batches: Vec::new(),
        }
    }

    /// The context the frame renders on.
    pub fn gpu(&self) -> &Arc<GpuContext> {
        &self.gpu
    }

    /// The frame's batch of type `T` (made on first use).
    pub fn get<T: FrameBatch + Default>(&mut self) -> &mut T {
        let found = self
            .batches
            .iter()
            .position(|b| (&**b as &dyn std::any::Any).is::<T>());
        let i = found.unwrap_or_else(|| {
            self.batches.push(Box::new(T::default()));
            self.batches.len() - 1
        });
        (&mut *self.batches[i] as &mut dyn std::any::Any)
            .downcast_mut()
            .expect("the batch's type")
    }

    /// Ends the group of what was added since the last one ([`FrameBatch::end_group`]).
    pub(crate) fn end_group(&mut self) {
        self.batches.iter_mut().for_each(|batch| batch.end_group());
    }

    /// Does every batch's work.
    pub(crate) fn flush(mut self, pool: &mut crate::pool::TexturePool) {
        let mut target = BatchTarget {
            gpu: &self.gpu,
            pool,
        };
        for batch in &mut self.batches {
            batch.flush(&mut target);
        }
    }
}

/// A proxy's frames drawn at the size of the item it stands in for (AE File ▸
/// Set Proxy): the layer keeps its size, the texels cover more layer pixels.
pub(crate) struct ScaledSource {
    pub inner: Arc<dyn LayerSource>,
    /// The item's size, layer pixels.
    pub size: [u32; 2],
}

impl LayerSource for ScaledSource {
    fn size(&self) -> [u32; 2] {
        self.size
    }

    fn content_hash(&self, time: Time) -> u64 {
        let mut h = rustc_hash::FxHasher::default();
        std::hash::Hash::hash(&(self.inner.content_hash(time), self.size), &mut h);
        std::hash::Hasher::finish(&h)
    }

    fn frame_rate(&self) -> Option<bae_model::FrameRate> {
        self.inner.frame_rate()
    }

    fn prefetch(&self, request: &SourceRequest) {
        self.inner.prefetch(request);
    }

    fn takes_texture(&self) -> bool {
        self.inner.takes_texture()
    }

    fn loose_bytes(&self, request: &SourceRequest) -> u64 {
        self.inner.loose_bytes(request)
    }

    fn batch(&self, batches: &mut FrameBatches, request: &SourceRequest) {
        let [w, h] = self.inner.size();
        let full = SourceRequest {
            roi: IRect::from_size(w, h),
            ..*request
        };
        self.inner.batch(batches, &full);
    }

    fn keep_ready(&self, batches: &mut FrameBatches, request: &SourceRequest) {
        self.inner.keep_ready(batches, request);
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        request: &SourceRequest,
    ) -> Result<GpuImage, RenderError> {
        let [w, h] = self.inner.size();
        let full = SourceRequest {
            roi: IRect::from_size(w, h),
            ..*request
        };
        let mut image = ctx.for_anybody(|ctx| self.inner.render(ctx, &full))?;
        // (Its texture may be larger.)
        let scale = f64::from(self.size[0].max(1)) / f64::from(image.texel_size()[0].max(1));
        image.pixel_scale = scale;
        image.rect = IRect::from_size(self.size[0], self.size[1]);
        Ok(image)
    }
}

impl fmt::Debug for dyn LayerSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LayerSource")
            .field("size", &self.size())
            .finish_non_exhaustive()
    }
}

/// Creates sources for [`CustomContent`] of one provider ID.
pub trait SourceProvider: Send + Sync {
    /// Provider ID matched against [`CustomContent::provider`].
    fn id(&self) -> &str;

    /// The source for `content`. Providers may cache by `content.hash`.
    fn source(&self, content: &CustomContent) -> Result<Arc<dyn LayerSource>, RenderError>;

    /// The filled outlines of `content` in layer pixels, for 3D extrusion
    /// (AE's Advanced 3D Geometry Options); `None` when the provider has
    /// none. Read-only: drawing does not depend on it.
    fn outlines(&self, _content: &CustomContent) -> Option<Arc<Outlines>> {
        None
    }

    /// The contours of `content` as bezier paths in layer pixels, in
    /// drawing order (AE's text outlines, AEGP_GetNewTextOutlines); `None`
    /// when the provider has none.
    fn paths(&self, _content: &CustomContent) -> Option<Arc<[bae_model::BezierPath]>> {
        None
    }

    /// `content` drawn as several 3D planes instead of one (a text layer's
    /// Per-character 3D); `None` when it is one plane.
    fn planes(&self, _content: &CustomContent) -> Option<Arc<[ContentPlane]>> {
        None
    }

    /// What a layer draws at the times of `contents` as pictures that only move, bottom
    /// first (a text layer's characters): blurred like layers, each drawn once. `None`
    /// when it changes in another way.
    fn moving(&self, _contents: &[CustomContent]) -> Option<Vec<MovingContent>> {
        None
    }
}

/// A picture that moves in its layer ([`SourceProvider::moving`]).
#[derive(Clone, Debug)]
pub struct MovingContent {
    /// What it draws, in layer space.
    pub content: CustomContent,
    pub opacity: f32,
    /// Where it is at each of the times: applied before the layer's transform.
    pub places: Vec<glam::DAffine2>,
}

/// One of the 3D planes a layer's content is drawn as (Per-character 3D: a
/// character).
#[derive(Clone, Debug)]
pub struct ContentPlane {
    /// The plane in the layer's space: applied before the layer's matrix.
    pub matrix: glam::DMat4,
    /// What the plane draws, in layer space.
    pub content: CustomContent,
}

/// The filled outlines of a source (layer pixels), by fill.
#[derive(Clone, Debug, Default)]
pub struct Outlines {
    pub fills: Vec<OutlineFill>,
}

/// One fill's outlines.
#[derive(Clone, Debug)]
pub struct OutlineFill {
    /// Straight RGBA (display-encoded, like solid colours).
    pub color: [f32; 4],
    /// Closed polylines (the last point joins the first), nonzero winding.
    pub contours: Vec<Vec<[f64; 2]>>,
}

/// Source providers by ID (built-in and plugin providers alike).
#[derive(Default)]
pub struct SourceProviders {
    providers: FxHashMap<String, Arc<dyn SourceProvider>>,
}

impl SourceProviders {
    /// No providers.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers (or replaces) a provider; returns the previous one.
    pub fn register(
        &mut self,
        provider: Arc<dyn SourceProvider>,
    ) -> Option<Arc<dyn SourceProvider>> {
        self.providers.insert(provider.id().to_owned(), provider)
    }

    /// The provider for `id`.
    pub fn get(&self, id: &str) -> Option<&Arc<dyn SourceProvider>> {
        self.providers.get(id)
    }

    /// Resolves custom content.
    pub fn resolve(&self, content: &CustomContent) -> Result<Arc<dyn LayerSource>, RenderError> {
        self.get(&content.provider)
            .ok_or_else(|| RenderError::MissingProvider(content.provider.clone()))?
            .source(content)
    }
}

impl fmt::Debug for SourceProviders {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.providers.keys()).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// A layer that cannot be drawn is told of once while it plays or is dragged, and again
    /// when it was edited or comes up later, in this project or another.
    #[test]
    fn an_undrawn_layer_is_told_of_again() {
        let layer = PrimPath::new("/comps/c/layers/l").unwrap();
        let start = Instant::now();
        let mut undrawn = Undrawn::default();
        let mut tell =
            |content, ms| undrawn.tell(&layer, content, start + Duration::from_millis(ms));
        assert!(tell(1, 0));
        // (Drawn again all the time for ten seconds.)
        assert!((1..=100).all(|k| !tell(1, k * 100)));
        assert!(tell(2, 10_100));
        assert!(!tell(3, 10_200));
        assert!(tell(4, 15_101));
        assert!(!tell(4, 15_200));
        assert!(tell(4, 21_000));
    }
}
