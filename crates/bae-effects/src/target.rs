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
    /// The frame's command encoder.
    fn encoder(&mut self) -> &mut wgpu::CommandEncoder;
    /// Submits the work encoded so far and goes on in a new encoder, so that
    /// no single submission runs long: Windows resets a device whose
    /// submission takes about two seconds (a slow GPU, WARP on a slow CPU).
    /// Images allocated before stay valid; the work stays in order.
    fn flush(&mut self) {}
    /// Source-stage input requested by this effect, if available.
    fn effect_input(&self, _layer: &PrimPath) -> Option<&GpuImage> {
        None
    }
    /// Input at the requested stage and comp time.
    fn effect_layer(&self, _dependency: &LayerDependency) -> Option<&GpuImage> {
        None
    }
    /// Layer-space coverage of the requested mask or mask stack.
    fn effect_mask(&self, _select: &MaskSelect) -> Option<&GpuImage> {
        None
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
    /// Working-format images of `regions` (rect, pixel scale), parts of one
    /// texture ([`bae_render::pack_parts`]; [`GpuImage::origin`] says where
    /// each is), for writing many images in one dispatch
    /// ([`bae_render::Effect::render_batch`]); separate textures when they do
    /// not fit in one.
    fn allocate_many(&mut self, regions: &[(IRect, f64)]) -> Result<Vec<GpuImage>, RenderError> {
        let sizes: Vec<_> = regions
            .iter()
            .map(|&(r, s)| bae_render::source::texels_for(r, s))
            .collect();
        let limit = self.gpu().device().limits().max_texture_dimension_2d;
        let Some((origins, [w, h])) = bae_render::pack_parts(&sizes, limit) else {
            return regions.iter().map(|&(r, s)| self.allocate(r, s)).collect();
        };
        let texture = self.allocate(IRect::from_size(w, h), 1.0)?;
        Ok(regions
            .iter()
            .zip(origins)
            .map(|(&(r, s), origin)| texture.part(origin, r, s))
            .collect())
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
        bae_render::Effect::render(effect, self, p, input, roi)
    }
    fn gpu(&self) -> &Arc<GpuContext> {
        self.gpu
    }

    fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    fn encoder(&mut self) -> &mut wgpu::CommandEncoder {
        self.encoder
    }

    fn flush(&mut self) {
        let fresh = self
            .gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("bae.effects.flush"),
            });
        let done = std::mem::replace(self.encoder, fresh);
        self.gpu.queue().submit([done.finish()]);
    }

    fn effect_input(&self, layer: &PrimPath) -> Option<&GpuImage> {
        EncodeContext::effect_input(self, layer)
    }

    fn effect_layer(&self, dependency: &LayerDependency) -> Option<&GpuImage> {
        EncodeContext::effect_layer(self, dependency)
    }

    fn effect_mask(&self, select: &MaskSelect) -> Option<&GpuImage> {
        EncodeContext::effect_mask(self, select)
    }

    fn allocate_format(
        &mut self,
        rect: IRect,
        pixel_scale: f64,
        format: wgpu::TextureFormat,
    ) -> Result<GpuImage, RenderError> {
        EncodeContext::allocate_format(self, rect, pixel_scale, format)
    }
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
    let rect = bae_render::graph::units(&input.rect.to_rect(), grid);
    let aligned = (input.pixel_scale - grid).abs() < 1e-9
        && f64::from(input.rect.x0) == f64::from(rect.x0) * grid
        && f64::from(input.rect.y0) == f64::from(rect.y0) * grid;
    let local = if aligned {
        let mut image = input.clone();
        image.rect = rect;
        image.pixel_scale = 1.;
        image
    } else {
        image_grid::sample_grid(target, input, rect, grid)?
    };
    let mut out = encode(target, &local, roi)?;
    if aligned && out.texture == local.texture && out.rect == local.rect {
        return Ok(input.clone());
    }
    out.rect = image_grid::pixel_rect(out.rect, grid);
    out.pixel_scale *= grid;
    Ok(out)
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

/// A self-contained target: its own command encoder and a simple texture pool
/// (textures are reused after [`Standalone::submit`] once no image refers to
/// them). For tests, benchmarks and tools; the renderer uses `EncodeContext`.
pub struct Standalone {
    gpu: Arc<GpuContext>,
    format: wgpu::TextureFormat,
    encoder: wgpu::CommandEncoder,
    pool: Vec<(wgpu::Texture, bool)>,
    layers: Vec<(LayerDependency, GpuImage)>,
    masks: Vec<(MaskSelect, GpuImage)>,
    /// Textures handed out (allocated or reused) since creation.
    pub allocations: usize,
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
            encoder,
            pool: Vec::new(),
            layers: Vec::new(),
            masks: Vec::new(),
            allocations: 0,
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
        let encoder = std::mem::replace(
            &mut self.encoder,
            self.gpu
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("bae.effects.standalone"),
                }),
        );
        let index = self.gpu.queue().submit([encoder.finish()]);
        for slot in &mut self.pool {
            slot.1 = false;
        }
        index
    }

    /// The command encoder (to record extra work, e.g. timer resolves).
    pub fn encoder_mut(&mut self) -> &mut wgpu::CommandEncoder {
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
        &mut self.encoder
    }

    /// Unlike [`Standalone::submit`], the pool's textures stay taken.
    fn flush(&mut self) {
        let fresh = self
            .gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("bae.effects.standalone"),
            });
        let done = std::mem::replace(&mut self.encoder, fresh);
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
        self.allocations += 1;
        alloc(&self.gpu, &mut self.pool, rect, pixel_scale, format)
    }
}

impl Standalone {
    /// Runs a declarative effect (it encodes and allocates at the same time,
    /// so it needs the encoder and the pool separately).
    pub fn render_declarative(
        &mut self,
        effect: &bae_plugin::DeclarativeEffect,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let Standalone {
            gpu,
            format,
            encoder,
            pool,
            allocations,
            ..
        } = self;
        let gpu = gpu.clone();
        let working = *format;
        let mut allocate = |rect: IRect, scale: f64, f: wgpu::TextureFormat| {
            *allocations += 1;
            alloc(&gpu, pool, rect, scale, f)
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
    rect: IRect,
    pixel_scale: f64,
    format: wgpu::TextureFormat,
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
    let texture = match pool
        .iter_mut()
        .find(|(t, used)| !*used && t.width() == w && t.height() == h && t.format() == format)
    {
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
                usage: IMAGE_USAGE,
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
