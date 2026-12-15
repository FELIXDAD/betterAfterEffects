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
    /// texture shared with other images ([`EncodeContext::allocate_many`]),
    /// `[0, 0]` otherwise. Only composites read parts; the executor gives
    /// every other reader an image of its own.
    pub origin: [u32; 2],
    /// A part of a shared texture (its bytes are its own texels).
    part: bool,
    /// Pool lease: the pooled texture is reused once every clone is dropped.
    _lease: Option<Arc<()>>,
}

impl GpuImage {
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
            _lease: None,
            channels: None,
        }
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

/// Texels left free between the parts of a shared texture.
pub const PART_GAP: u32 = 2;

/// Places parts of `sizes` texels in one texture, side by side in rows
/// (tallest first) with [`PART_GAP`] texels around each: their origins, in
/// the order given, and the texture's size; `None` when the texture would be
/// more than `limit` texels on a side.
pub fn pack_parts(sizes: &[[u32; 2]], limit: u32) -> Option<(Vec<[u32; 2]>, [u32; 2])> {
    let padded = |s: [u32; 2]| [s[0] + PART_GAP, s[1] + PART_GAP];
    let area: u64 = sizes
        .iter()
        .map(|&s| {
            let [w, h] = padded(s);
            u64::from(w) * u64::from(h)
        })
        .sum();
    let widest = sizes.iter().map(|&s| padded(s)[0]).max()?;
    let width = ((area as f64).sqrt().ceil() as u32).max(widest).min(limit);
    let mut by_height: Vec<usize> = (0..sizes.len()).collect();
    by_height.sort_by_key(|&i| std::cmp::Reverse(sizes[i][1]));
    let mut origins = vec![[0, 0]; sizes.len()];
    let (mut x, mut y, mut row, mut used) = (0u32, 0u32, 0u32, 0u32);
    for i in by_height {
        let [w, h] = padded(sizes[i]);
        if x + w > width {
            (x, y, row) = (0, y + row, 0);
        }
        origins[i] = [x, y];
        x += w;
        row = row.max(h);
        used = used.max(x);
    }
    let size = [used.max(1), (y + row).max(1)];
    (size[0] <= limit && size[1] <= limit).then_some((origins, size))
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
    /// The frame's command encoder (work is submitted with the frame).
    pub encoder: &'a mut wgpu::CommandEncoder,
    /// Working texture format.
    pub format: wgpu::TextureFormat,
    pub(crate) allocator: &'a mut dyn ImageAllocator,
    pub(crate) intermediates: Option<crate::cache::IntermediateImages<'a>>,
    pub(crate) effect_inputs: &'a [(LayerDependency, GpuImage)],
    pub(crate) effect_masks: &'a [(MaskSelect, GpuImage)],
}

impl EncodeContext<'_> {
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

    /// Images of `regions` (rect, pixel scale), parts of one pooled texture
    /// ([`pack_parts`]): for effects that write many images in one dispatch
    /// ([`crate::Effect::render_batch`]). Each part is
    /// [`GpuImage::origin`] texels into the texture; separate textures when
    /// they do not fit in one.
    pub fn allocate_many(
        &mut self,
        regions: &[(IRect, f64)],
    ) -> Result<Vec<GpuImage>, RenderError> {
        let sizes: Vec<_> = regions.iter().map(|&(r, s)| texels_for(r, s)).collect();
        let limit = self.gpu.device().limits().max_texture_dimension_2d;
        let Some((origins, [w, h])) = pack_parts(&sizes, limit) else {
            return regions.iter().map(|&(r, s)| self.allocate(r, s)).collect();
        };
        let texture = self.allocate(IRect::from_size(w, h), 1.0)?;
        Ok(regions
            .iter()
            .zip(origins)
            .map(|(&(r, s), origin)| texture.part(origin, r, s))
            .collect())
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

    /// Produces an image covering at least `request.roi`. Implementations either
    /// return a texture they own (decoded footage: zero copy) or draw into an
    /// image from [`EncodeContext::allocate`].
    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        request: &SourceRequest,
    ) -> Result<GpuImage, RenderError>;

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
}

/// Work several sources of one frame share ([`LayerSource::batch`]).
pub trait FrameBatch: std::any::Any {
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

    fn batch(&self, batches: &mut FrameBatches, request: &SourceRequest) {
        let [w, h] = self.inner.size();
        let full = SourceRequest {
            roi: IRect::from_size(w, h),
            ..*request
        };
        self.inner.batch(batches, &full);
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
        let mut image = self.inner.render(ctx, &full)?;
        let scale = f64::from(self.size[0].max(1)) / f64::from(image.texture.width().max(1));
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

    /// `content` drawn as several 3D planes instead of one (a text layer's
    /// Per-character 3D); `None` when it is one plane.
    fn planes(&self, _content: &CustomContent) -> Option<Arc<[ContentPlane]>> {
        None
    }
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
