//! Where an effect encodes its work: the renderer's [`EncodeContext`] or a
//! [`Standalone`] target (tests, benchmarks, tools) with its own encoder and
//! texture pool.
//!
//! `bae_render::EncodeContext` cannot be built outside `bae-render` (its
//! allocator is crate-private, request R04-12), so every built-in effect
//! implements [`TargetEffect::encode`] against [`EffectTarget`] and its
//! `Effect::render` forwards to it.

use std::sync::Arc;

use bae_gpu::{GpuContext, wgpu};
use bae_model::PrimPath;
use bae_render::effect::{LayerDependency, MaskSelect};
use bae_render::{EffectParams, EncodeContext, GpuImage, IRect, ImageAlpha, RenderError};

/// GPU access while an effect is encoded.
pub trait EffectTarget {
    /// A reusable intermediate; targets without frame caching return none.
    fn cached_image(&mut self, _key: bae_render::FrameKey) -> Option<GpuImage> {
        None
    }
    /// Keep a derived image across renders on this target.
    fn remember_image(&mut self, _key: bae_render::FrameKey, _image: GpuImage) {}
    /// Encode an existing declarative pass into this target and its texture pool.
    fn declarative(
        &mut self,
        effect: &bae_plugin::DeclarativeEffect,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError>;
    /// The shared GPU context.
    fn gpu(&self) -> &Arc<GpuContext>;
    /// Working texture format.
    fn format(&self) -> wgpu::TextureFormat;
    /// The frame's command encoder. Ends the open compute pass first
    /// ([`Self::compute_pass`]), so what is recorded next comes after every
    /// dispatch before it.
    fn encoder(&mut self) -> &mut wgpu::CommandEncoder;
    /// A compute pass open on the frame's encoder, shared by consecutive
    /// dispatches: each pass costs a command buffer of its own on some
    /// backends (Metal), more than the dispatches in it, and dispatches in one
    /// pass still run in order with their dependencies synchronised.
    fn compute_pass(&mut self) -> &mut wgpu::ComputePass<'static>;
    /// Submits the work encoded so far and goes on in a new encoder, so that
    /// no single submission runs long: Windows resets a device whose
    /// submission takes about two seconds (a slow GPU, WARP on a slow CPU).
    /// Images allocated before stay valid; the work stays in order.
    fn flush(&mut self) {}
    /// [`Self::flush`] of one part of long work: when several parts are on the
    /// queue already, waits for one (not on the UI thread).
    fn flush_part(&mut self, pace: &bae_gpu::Pace) -> Result<(), RenderError> {
        self.flush();
        pace.submitted(self.gpu());
        if bae_render::is_interactive_thread() {
            return Ok(());
        }
        pace.wait(self.gpu())
            .map_err(|e| RenderError::Other(e.to_string()))
    }
    /// Source-stage input requested by this effect, if available.
    fn effect_input(&self, _layer: &PrimPath) -> Option<&GpuImage> {
        None
    }
    /// Input at the requested stage and comp time.
    fn effect_layer(&self, _dependency: &LayerDependency) -> Option<&GpuImage> {
        None
    }
    /// For a transition: the picture that comes ([`EncodeContext::transition_other`]).
    fn transition_other(&self) -> Option<&GpuImage> {
        self.effect_layer(&LayerDependency::comes())
    }
    /// That input when the effect may write into it and return it as its
    /// output ([`EncodeContext::writable_effect_layer`]).
    fn writable_effect_layer(&self, _dependency: &LayerDependency) -> Option<&GpuImage> {
        None
    }
    /// Layer-space coverage of the requested mask or mask stack.
    fn effect_mask(&self, _select: &MaskSelect) -> Option<&GpuImage> {
        None
    }
    /// Whether an input is still to change ([`EncodeContext::late`]): nothing
    /// made of it may be kept for another render.
    fn late(&self) -> bool {
        false
    }

    /// A working-format image covering `rect` (contents undefined), usable as a
    /// storage texture.
    fn allocate(&mut self, rect: IRect, pixel_scale: f64) -> Result<GpuImage, RenderError> {
        self.allocate_format(rect, pixel_scale, self.format())
    }
    /// A pooled intermediate in a specific attachment format.
    fn allocate_format(
        &mut self,
        rect: IRect,
        pixel_scale: f64,
        format: wgpu::TextureFormat,
    ) -> Result<GpuImage, RenderError>;
    /// [`Self::allocate_format`] for an image that render passes alone write.
    fn allocate_drawn(
        &mut self,
        rect: IRect,
        pixel_scale: f64,
        format: wgpu::TextureFormat,
    ) -> Result<GpuImage, RenderError>;
}

/// A target whose working images are of another format, for a part of an effect.
pub(crate) struct InFormat<'a>(pub &'a mut dyn EffectTarget, pub wgpu::TextureFormat);

impl EffectTarget for InFormat<'_> {
    fn declarative(
        &mut self,
        effect: &bae_plugin::DeclarativeEffect,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.0.declarative(effect, p, input, roi)
    }
    fn gpu(&self) -> &Arc<GpuContext> {
        self.0.gpu()
    }
    fn format(&self) -> wgpu::TextureFormat {
        self.1
    }
    fn encoder(&mut self) -> &mut wgpu::CommandEncoder {
        self.0.encoder()
    }
    fn compute_pass(&mut self) -> &mut wgpu::ComputePass<'static> {
        self.0.compute_pass()
    }
    fn flush(&mut self) {
        self.0.flush();
    }
    fn allocate_format(
        &mut self,
        rect: IRect,
        pixel_scale: f64,
        format: wgpu::TextureFormat,
    ) -> Result<GpuImage, RenderError> {
        self.0.allocate_format(rect, pixel_scale, format)
    }
    fn allocate_drawn(
        &mut self,
        rect: IRect,
        pixel_scale: f64,
        format: wgpu::TextureFormat,
    ) -> Result<GpuImage, RenderError> {
        self.0.allocate_drawn(rect, pixel_scale, format)
    }
}

impl EffectTarget for EncodeContext<'_> {
    fn cached_image(&mut self, key: bae_render::FrameKey) -> Option<GpuImage> {
        EncodeContext::cached_image(self, key)
    }
    fn remember_image(&mut self, key: bae_render::FrameKey, image: GpuImage) {
        EncodeContext::remember_image(self, key, image)
    }
    fn declarative(
        &mut self,
        effect: &bae_plugin::DeclarativeEffect,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.end_compute_pass();
        bae_render::Effect::render(effect, self, p, input, roi)
    }
    fn gpu(&self) -> &Arc<GpuContext> {
        self.gpu
    }

    fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    fn encoder(&mut self) -> &mut wgpu::CommandEncoder {
        EncodeContext::encoder(self)
    }

    fn compute_pass(&mut self) -> &mut wgpu::ComputePass<'static> {
        EncodeContext::compute_pass(self)
    }

    fn flush(&mut self) {
        EncodeContext::flush(self);
    }

    fn effect_input(&self, layer: &PrimPath) -> Option<&GpuImage> {
        EncodeContext::effect_input(self, layer)
    }

    fn effect_layer(&self, dependency: &LayerDependency) -> Option<&GpuImage> {
        EncodeContext::effect_layer(self, dependency)
    }

    fn writable_effect_layer(&self, dependency: &LayerDependency) -> Option<&GpuImage> {
        EncodeContext::writable_effect_layer(self, dependency)
    }

    fn effect_mask(&self, select: &MaskSelect) -> Option<&GpuImage> {
        EncodeContext::effect_mask(self, select)
    }
    fn late(&self) -> bool {
        EncodeContext::late(self)
    }

    fn allocate_format(
        &mut self,
        rect: IRect,
        pixel_scale: f64,
        format: wgpu::TextureFormat,
    ) -> Result<GpuImage, RenderError> {
        EncodeContext::allocate_format(self, rect, pixel_scale, format)
    }

    fn allocate_drawn(
        &mut self,
        rect: IRect,
        pixel_scale: f64,
        format: wgpu::TextureFormat,
    ) -> Result<GpuImage, RenderError> {
        EncodeContext::allocate_drawn(self, rect, pixel_scale, format)
    }
}

/// Whether `input` lies on the texel grid its effect works in: then
/// [`in_texel_space`] hands it on as it is, without resampling it.
pub(crate) fn texel_aligned(params: &EffectParams<'_>, input: &GpuImage) -> bool {
    let grid = crate::effects::image_grid::grid_scale(params, input);
    let rect = bae_render::graph::units(&input.rect.to_rect(), grid);
    (input.pixel_scale - grid).abs() < 1e-9
        && f64::from(input.rect.x0) == f64::from(rect.x0) * grid
        && f64::from(input.rect.y0) == f64::from(rect.y0) * grid
}

/// Runs a pixel-indexed effect in the same render grid as its ROI and spatial
/// parameters. Footage can arrive at native density and a continuous raster
/// can start between grid lines. Only those inputs need a GPU sampling pass.
pub(crate) fn in_texel_space(
    target: &mut dyn EffectTarget,
    params: &EffectParams<'_>,
    input: &GpuImage,
    roi: IRect,
    encode: impl FnOnce(&mut dyn EffectTarget, &GpuImage, IRect) -> Result<GpuImage, RenderError>,
) -> Result<GpuImage, RenderError> {
    use crate::effects::image_grid;
    let grid = image_grid::grid_scale(params, input);
    let aligned = texel_aligned(params, input);
    let local = on_texels(target, params, input)?;
    let mut out = encode(target, &local, roi)?;
    if aligned && out.texture == local.texture && out.rect == local.rect {
        return Ok(input.clone());
    }
    out.rect = image_grid::pixel_rect(out.rect, grid);
    out.pixel_scale *= grid;
    Ok(out)
}

/// `input` as [`in_texel_space`] gives it to an effect.
pub(crate) fn on_texels(
    target: &mut dyn EffectTarget,
    params: &EffectParams<'_>,
    input: &GpuImage,
) -> Result<GpuImage, RenderError> {
    use crate::effects::image_grid;
    let grid = image_grid::grid_scale(params, input);
    let rect = bae_render::graph::units(&input.rect.to_rect(), grid);
    if !texel_aligned(params, input) {
        return image_grid::sample_grid(target, input, rect, grid);
    }
    let mut image = input.clone();
    image.rect = rect;
    image.pixel_scale = 1.;
    Ok(image)
}

/// An effect that can encode into any [`EffectTarget`]. Every built-in effect
/// and [`crate::DeclarativeEffect`] implements it; `bae_render::Effect::render`
/// forwards here.
pub trait TargetEffect: bae_render::Effect {
    /// Same contract as `bae_render::Effect::render`.
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError>;
}

/// Usage of every image a [`Standalone`] target hands out.
pub const IMAGE_USAGE: wgpu::TextureUsages = wgpu::TextureUsages::TEXTURE_BINDING
    .union(wgpu::TextureUsages::STORAGE_BINDING)
    .union(wgpu::TextureUsages::RENDER_ATTACHMENT)
    .union(wgpu::TextureUsages::COPY_SRC)
    .union(wgpu::TextureUsages::COPY_DST);

/// The same without storage: images that are only drawn into.
const DRAWN_USAGE: wgpu::TextureUsages =
    IMAGE_USAGE.difference(wgpu::TextureUsages::STORAGE_BINDING);

/// A self-contained target: its own command encoder and a simple texture pool
/// (textures are reused after [`Standalone::submit`] once no image refers to
/// them). For tests, benchmarks and tools; the renderer uses `EncodeContext`.
pub struct Standalone {
    gpu: Arc<GpuContext>,
    format: wgpu::TextureFormat,
    /// The compute pass open on `encoder` ([`EffectTarget::compute_pass`]);
    /// declared first so it ends before the encoder goes.
    compute: Option<wgpu::ComputePass<'static>>,
    encoder: wgpu::CommandEncoder,
    pool: Vec<(wgpu::Texture, bool)>,
    layers: Vec<(LayerDependency, GpuImage)>,
    masks: Vec<(MaskSelect, GpuImage)>,
    /// Textures handed out (allocated or reused) since creation.
    pub allocations: usize,
    /// Texels of the largest of them.
    pub largest: u64,
    /// Texels of all of them together.
    pub texels: u64,
    /// One with more is refused (for tests: what a huge control asks for).
    pub most: u64,
}

impl std::fmt::Debug for Standalone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Standalone")
            .field("format", &self.format)
            .field("pool", &self.pool.len())
            .finish_non_exhaustive()
    }
}

impl Standalone {
    /// A target on `gpu` with working format `format` (RGBA16F or RGBA32F).
    pub fn new(gpu: Arc<GpuContext>, format: wgpu::TextureFormat) -> Self {
        let encoder = gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("bae.effects.standalone"),
            });
        Self {
            gpu,
            format,
            compute: None,
            encoder,
            pool: Vec::new(),
            layers: Vec::new(),
            masks: Vec::new(),
            allocations: 0,
            largest: 0,
            texels: 0,
            most: u64::MAX,
        }
    }

    /// Supplies pre-rendered dependency images for a test or benchmark.
    pub fn set_effect_inputs(
        &mut self,
        layers: Vec<(LayerDependency, GpuImage)>,
        masks: Vec<(MaskSelect, GpuImage)>,
    ) {
        self.layers = layers;
        self.masks = masks;
    }

    /// Submits the recorded work and starts a new encoder.
    pub fn submit(&mut self) -> wgpu::SubmissionIndex {
        self.compute = None;
        let encoder = std::mem::replace(
            &mut self.encoder,
            self.gpu
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("bae.effects.standalone"),
                }),
        );
        self.gpu.flush_writes();
        let index = self.gpu.queue().submit([encoder.finish()]);
        for slot in &mut self.pool {
            slot.1 = false;
        }
        index
    }

    /// The command encoder (to record extra work, e.g. timer resolves).
    pub fn encoder_mut(&mut self) -> &mut wgpu::CommandEncoder {
        self.compute = None;
        &mut self.encoder
    }

    /// Submits and waits until the GPU is idle.
    pub fn finish(&mut self) -> Result<(), RenderError> {
        self.submit();
        self.gpu
            .wait_idle()
            .map_err(|e| RenderError::Other(e.to_string()))
    }

    /// Wraps an existing texture as an image covering `rect`.
    pub fn image(texture: wgpu::Texture, rect: IRect, alpha: ImageAlpha) -> GpuImage {
        let mut image = GpuImage::from_texture(texture, alpha);
        image.rect = rect;
        image
    }

    /// Runs `effect` on `input` for `output_roi`.
    pub fn render(
        &mut self,
        effect: &dyn TargetEffect,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        effect.encode(self, params, input, output_roi)
    }
}

impl EffectTarget for Standalone {
    fn declarative(
        &mut self,
        effect: &bae_plugin::DeclarativeEffect,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.render_declarative(effect, p, input, roi)
    }
    fn gpu(&self) -> &Arc<GpuContext> {
        &self.gpu
    }

    fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    fn encoder(&mut self) -> &mut wgpu::CommandEncoder {
        self.compute = None;
        &mut self.encoder
    }

    fn compute_pass(&mut self) -> &mut wgpu::ComputePass<'static> {
        let encoder = &mut self.encoder;
        self.compute.get_or_insert_with(|| {
            encoder
                .begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("bae.effects.standalone"),
                    timestamp_writes: None,
                })
                .forget_lifetime()
        })
    }

    /// Unlike [`Standalone::submit`], the pool's textures stay taken.
    fn flush(&mut self) {
        self.compute = None;
        let fresh = self
            .gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("bae.effects.standalone"),
            });
        let done = std::mem::replace(&mut self.encoder, fresh);
        self.gpu.flush_writes();
        self.gpu.queue().submit([done.finish()]);
    }

    fn effect_input(&self, layer: &PrimPath) -> Option<&GpuImage> {
        self.layers
            .iter()
            .find(|(dependency, _)| dependency.layer == *layer)
            .map(|(_, image)| image)
    }

    fn effect_layer(&self, dependency: &LayerDependency) -> Option<&GpuImage> {
        self.layers
            .iter()
            .find(|(key, _)| key == dependency)
            .map(|(_, image)| image)
    }

    fn effect_mask(&self, select: &MaskSelect) -> Option<&GpuImage> {
        self.masks
            .iter()
            .find(|(key, _)| key == select)
            .map(|(_, image)| image)
    }

    fn allocate_format(
        &mut self,
        rect: IRect,
        pixel_scale: f64,
        format: wgpu::TextureFormat,
    ) -> Result<GpuImage, RenderError> {
        self.count(rect)?;
        let size = (rect, pixel_scale);
        alloc(&self.gpu, &mut self.pool, size, format, IMAGE_USAGE)
    }

    fn allocate_drawn(
        &mut self,
        rect: IRect,
        pixel_scale: f64,
        format: wgpu::TextureFormat,
    ) -> Result<GpuImage, RenderError> {
        self.count(rect)?;
        let size = (rect, pixel_scale);
        alloc(&self.gpu, &mut self.pool, size, format, DRAWN_USAGE)
    }
}

/// Another texture of the size of `rect` is handed out, unless that is more than `most`.
fn count(
    [allocations, largest, texels]: [&mut u64; 3],
    most: u64,
    rect: IRect,
) -> Result<(), RenderError> {
    let area = rect.area().max(1);
    *allocations += 1;
    *largest = area.max(*largest);
    *texels += area;
    if area > most {
        let [w, h] = rect.size();
        return Err(RenderError::Other(format!("an image of {w} × {h}")));
    }
    Ok(())
}

impl Standalone {
    fn count(&mut self, rect: IRect) -> Result<(), RenderError> {
        let mut allocations = self.allocations as u64;
        let counts = [&mut allocations, &mut self.largest, &mut self.texels];
        let counted = count(counts, self.most, rect);
        self.allocations = allocations as usize;
        counted
    }

    /// Runs a declarative effect (it encodes and allocates at the same time,
    /// so it needs the encoder and the pool separately).
    pub fn render_declarative(
        &mut self,
        effect: &bae_plugin::DeclarativeEffect,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.compute = None;
        let Standalone {
            gpu,
            format,
            encoder,
            pool,
            allocations,
            largest,
            texels,
            most,
            ..
        } = self;
        let most = *most;
        let gpu = gpu.clone();
        let working = *format;
        let mut allocate = |rect: IRect, scale: f64, f: wgpu::TextureFormat, drawn: bool| {
            let mut n = *allocations as u64;
            let counted = count([&mut n, largest, texels], most, rect);
            *allocations = n as usize;
            counted?;
            let usage = if drawn { DRAWN_USAGE } else { IMAGE_USAGE };
            alloc(&gpu, pool, (rect, scale), f, usage)
        };
        effect.render_with(
            &gpu,
            encoder,
            working,
            &mut allocate,
            params,
            input,
            output_roi,
        )
    }
}

fn alloc(
    gpu: &GpuContext,
    pool: &mut Vec<(wgpu::Texture, bool)>,
    (rect, pixel_scale): (IRect, f64),
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> Result<GpuImage, RenderError> {
    let [w, h] = [rect.width().max(1), rect.height().max(1)];
    let limit = gpu.limits().max_texture_dimension_2d;
    if w > limit || h > limit {
        return Err(RenderError::TooLarge {
            width: w,
            height: h,
            limit,
        });
    }
    // Reuse a texture of the exact size that is free in this batch (textures are
    // marked free again by `Standalone::submit`).
    let fits = |t: &wgpu::Texture| {
        [t.width(), t.height()] == [w, h] && t.format() == format && t.usage() == usage
    };
    let texture = match pool.iter_mut().find(|(t, used)| !*used && fits(t)) {
        Some(slot) => {
            slot.1 = true;
            slot.0.clone()
        }
        None => {
            let t = gpu.device().create_texture(&wgpu::TextureDescriptor {
                label: Some("bae.effects.standalone.image"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            });
            pool.push((t.clone(), true));
            t
        }
    };
    let mut image = GpuImage::from_texture(texture, ImageAlpha::Premultiplied);
    image.rect = rect;
    image.pixel_scale = pixel_scale;
    Ok(image)
}
