//! Headless entry points for testing layer sources, effects and plugin hosts
//! outside this crate (05 vector/text, 07 effects, 19 plugins), on the shared
//! GPU device without a renderer or a window.
//!
//! ```no_run
//! # use std::sync::Arc;
//! # fn demo(gpu: Arc<bae_gpu::GpuContext>, source: &dyn bae_render::LayerSource) -> Result<(), bae_render::RenderError> {
//! use bae_render::{IRect, SourceRequest, testing};
//! let image = testing::render_source(&gpu, source, &SourceRequest {
//!     roi: IRect::new(-50, -50, 50, 50),
//!     scale: 2.0,
//!     time: bae_model::Time::ZERO,
//! })?;
//! let pixels = testing::read_pixels(&gpu, &image)?; // premultiplied f32 RGBA, texel order
//! # Ok(()) }
//! ```

use std::sync::Arc;

use bae_gpu::{GpuContext, wgpu};

use crate::effect::{Effect, EffectParams};
use crate::error::RenderError;
use crate::geom::IRect;
use crate::pool::TexturePool;
use crate::source::{EncodeContext, GpuImage, ImageAlpha, LayerSource, SourceRequest};

/// The working format of tests (the renderer's default).
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

thread_local! {
    static WRITABLE_INPUTS: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// Runs `f` with no effect allowed to overwrite an input
/// ([`EncodeContext::writable_effect_layer`] is always `None` on this
/// thread): to compare an effect's in-place path with the copy it saves.
pub fn without_writable_inputs<R>(f: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            WRITABLE_INPUTS.with(|w| w.set(self.0));
        }
    }
    let _restore = Restore(WRITABLE_INPUTS.with(|w| w.replace(false)));
    f()
}

/// Whether effects may be given inputs to overwrite (see
/// [`without_writable_inputs`]).
pub(crate) fn writable_inputs_allowed() -> bool {
    WRITABLE_INPUTS.with(std::cell::Cell::get)
}

thread_local! {
    static OUTPUT_REFUSED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static TEXTURES_REFUSED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The next `times` textures frames on this thread draw into are new ones, and find no
/// graphics memory.
pub fn refuse_textures(times: u32) {
    TEXTURES_REFUSED.set(times);
}

pub(crate) fn refuses_textures() -> bool {
    TEXTURES_REFUSED.get() > 0
}

pub(crate) fn refuse_texture_memory() {
    if let Some(left) = TEXTURES_REFUSED.get().checked_sub(1) {
        TEXTURES_REFUSED.set(left);
        bae_gpu::simulate_out_of_memory();
    }
}

/// The next `times` frames an export on this thread reads back find no graphics memory for
/// what that takes.
pub fn refuse_output(times: u32) {
    OUTPUT_REFUSED.set(times);
}

pub(crate) fn refuse_output_memory() {
    if let Some(left) = OUTPUT_REFUSED.get().checked_sub(1) {
        OUTPUT_REFUSED.set(left);
        bae_gpu::simulate_out_of_memory();
    }
}

thread_local! {
    static KEPT_WHOLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Still pictures this thread opens in `f` stay on the GPU in the working format,
/// all of them (not as small as they can be kept): what they looked like before.
pub fn with_pictures_kept_whole<R>(f: impl FnOnce() -> R) -> R {
    KEPT_WHOLE.set(true);
    let result = f();
    KEPT_WHOLE.set(false);
    result
}

#[cfg(feature = "media")]
pub(crate) fn pictures_kept_whole() -> bool {
    KEPT_WHOLE.get()
}

thread_local! {
    static FEW_RECORDS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` with room for a single draw reserved for each frame of this
/// thread, as if the others had not been counted.
pub fn with_few_records<R>(f: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            FEW_RECORDS.with(|b| b.set(self.0));
        }
    }
    let _restore = Restore(FEW_RECORDS.with(|b| b.replace(true)));
    f()
}

pub(crate) fn few_records() -> bool {
    FEW_RECORDS.with(std::cell::Cell::get)
}

static WITHOUT_ROOM: parking_lot::Mutex<std::collections::BTreeSet<&'static str>> =
    parking_lot::Mutex::new(std::collections::BTreeSet::new());

pub(crate) fn note_without_room(what: &'static str) {
    WITHOUT_ROOM.lock().insert(what);
}

/// The kinds of records some frame found no room for in [`with_few_records`].
pub fn records_without_room() -> Vec<&'static str> {
    WITHOUT_ROOM.lock().iter().copied().collect()
}

thread_local! {
    static FRAME_BUDGET: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    static MUST_SAVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LAST_PLAN: std::cell::Cell<FramePlan> = const { std::cell::Cell::new(FramePlan::NONE) };
}

/// Runs `f` with frames of this thread drawn in parts as soon as their
/// textures would take more than `bytes`.
pub fn with_frame_budget<R>(bytes: u64, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<u64>);
    impl Drop for Restore {
        fn drop(&mut self) {
            FRAME_BUDGET.with(|b| b.set(self.0));
        }
    }
    let _restore = Restore(FRAME_BUDGET.with(|b| b.replace(Some(bytes))));
    f()
}

/// [`with_frame_budget`], but in parts only where that takes less memory, as
/// outside of tests.
pub fn with_frame_budget_that_saves<R>(bytes: u64, f: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            MUST_SAVE.with(|b| b.set(self.0));
        }
    }
    let _restore = Restore(MUST_SAVE.with(|b| b.replace(true)));
    with_frame_budget(bytes, f)
}

pub(crate) fn parts_must_save() -> bool {
    MUST_SAVE.with(std::cell::Cell::get)
}

pub(crate) fn frame_budget() -> Option<u64> {
    FRAME_BUDGET.with(std::cell::Cell::get)
}

/// How the last frame of this thread was drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FramePlan {
    /// Nodes drawn, composites drawn in parts once per part.
    pub steps: usize,
    /// How many of those are parts of a composite with more to come.
    pub parts: usize,
    /// Bytes its textures were expected to take at most.
    pub expected: u64,
}

impl FramePlan {
    const NONE: Self = Self {
        steps: 0,
        parts: 0,
        expected: 0,
    };
}

/// See [`FramePlan`].
pub fn last_frame_plan() -> FramePlan {
    LAST_PLAN.with(std::cell::Cell::get)
}

pub(crate) fn note_frame_plan(plan: FramePlan) {
    LAST_PLAN.with(|p| p.set(plan));
}

thread_local! {
    static DRAWN_ONTO: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Composites this thread drew onto the image their first op only copies
/// (instead of drawing it into a texture of their own) since the last call.
pub fn take_drawn_onto() -> u32 {
    DRAWN_ONTO.with(|n| n.replace(0))
}

pub(crate) fn count_drawn_onto() {
    DRAWN_ONTO.with(|n| n.set(n.get() + 1));
}

thread_local! {
    static LEFTOVERS: std::cell::RefCell<Option<Leftovers>> =
        const { std::cell::RefCell::new(None) };
}

/// What [`with_leftovers`] puts into textures.
#[derive(Clone)]
pub(crate) struct Leftovers {
    queue: wgpu::Queue,
    garbage: bool,
}

/// Runs `f` with every image in a new texture that holds something from before:
/// NaN and 1000 in turns with `garbage`, else zeros. In a preview
/// ([`crate::Renderer::set_continuous_preview`]) the textures are larger than
/// they would be. The same picture both ways means that nothing reads texels
/// that nobody wrote for the image.
pub fn with_leftovers<R>(gpu: &GpuContext, garbage: bool, f: impl FnOnce() -> R) -> R {
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            LEFTOVERS.with(|l| l.replace(None));
        }
    }
    let queue = gpu.queue().clone();
    LEFTOVERS.with(|l| l.replace(Some(Leftovers { queue, garbage })));
    let _restore = Restore;
    f()
}

pub(crate) fn leftovers() -> Option<Leftovers> {
    LEFTOVERS.with(|l| l.borrow().clone())
}

impl Leftovers {
    /// Fills `texture`, before anything recorded so far runs: it has to be new.
    pub fn fill(&self, texture: &wgpu::Texture) {
        let format = texture.format();
        let texel = format.block_copy_size(None).unwrap_or(8) as usize;
        let channels = usize::from(format.components());
        // Little-endian, half and single precision.
        let values: [&[u8]; 2] = match texel / channels {
            _ if !self.garbage => [&[0], &[0]],
            2 => [&[0x00, 0x7E], &[0xD0, 0x63]],
            4 => [&[0, 0, 0xC0, 0x7F], &[0, 0, 0x7A, 0x44]],
            _ => [&[0xFF], &[0x7F]],
        };
        let [w, h] = [texture.width(), texture.height()];
        let data: Vec<u8> = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x + y) as usize % 2))
            .flat_map(|i| values[i].iter().copied().cycle().take(texel))
            .collect();
        self.queue.write_texture(
            texture.as_image_copy(),
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * texel as u32),
                rows_per_image: None,
            },
            texture.size(),
        );
    }
}

struct Allocator {
    pool: TexturePool,
    gpu: Arc<GpuContext>,
}

impl crate::source::ImageAllocator for Allocator {
    fn allocate(
        &mut self,
        rect: IRect,
        pixel_scale: f64,
        format: wgpu::TextureFormat,
    ) -> Result<GpuImage, RenderError> {
        self.pool
            .acquire_written(self.gpu.device(), format, rect, pixel_scale)
    }

    fn allocate_drawn(
        &mut self,
        rect: IRect,
        pixel_scale: f64,
        format: wgpu::TextureFormat,
    ) -> Result<GpuImage, RenderError> {
        self.pool
            .acquire_target(self.gpu.device(), format, rect, pixel_scale)
    }
}

/// Runs `f` with an [`EncodeContext`] over a fresh texture pool and command
/// encoder, then submits the encoded work. Use it to call
/// [`LayerSource::render`] / [`Effect::render`] (or your own encoding code)
/// exactly as the renderer does.
pub fn with_encode_context<R>(
    gpu: &Arc<GpuContext>,
    f: impl FnOnce(&mut EncodeContext<'_>) -> Result<R, RenderError>,
) -> Result<R, RenderError> {
    let mut alloc = Allocator {
        pool: TexturePool::new(0),
        gpu: gpu.clone(),
    };
    let mut encoder = gpu
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("bae-render.testing"),
        });
    let result = {
        let mut ctx = EncodeContext {
            gpu,
            encoder: &mut encoder,
            format: FORMAT,
            allocator: &mut alloc,
            intermediates: None,
            effect_inputs: &[],
            writable_inputs: &[],
            effect_masks: &[],
            compute: None,
            before: None,
            late: false,
            reader: Default::default(),
        };
        f(&mut ctx)
    };
    gpu.flush_writes();
    gpu.queue().submit([encoder.finish()]);
    result
}

/// Renders `source` for `request`.
pub fn render_source(
    gpu: &Arc<GpuContext>,
    source: &dyn LayerSource,
    request: &SourceRequest,
) -> Result<GpuImage, RenderError> {
    with_encode_context(gpu, |ctx| source.render(ctx, request))
}

/// Applies `effect` to `input`, producing at least `output_roi` (pixels of the
/// input's space). Build `params` with [`EffectParams::new`] and set the fields
/// the effect reads.
pub fn render_effect(
    gpu: &Arc<GpuContext>,
    effect: &dyn Effect,
    params: &EffectParams<'_>,
    input: &GpuImage,
    output_roi: IRect,
) -> Result<GpuImage, RenderError> {
    with_encode_context(gpu, |ctx| effect.render(ctx, params, input, output_roi))
}

/// Uploads premultiplied RGBA (`rect` texels at `pixel_scale`, row-major,
/// `texel_size` long) as a working-format image, e.g. an effect input.
pub fn upload(
    gpu: &Arc<GpuContext>,
    rect: IRect,
    pixel_scale: f64,
    pixels: &[[f32; 4]],
) -> Result<GpuImage, RenderError> {
    let [w, h] = crate::source::texels_for(rect, pixel_scale);
    if pixels.len() != (w * h) as usize {
        return Err(RenderError::Other(format!(
            "upload: {} pixels for {w}×{h} texels",
            pixels.len()
        )));
    }
    let data: Vec<u8> = pixels
        .iter()
        .flat_map(|p| p.map(|v| half::f16::from_f32(v).to_bits()))
        .flat_map(u16::to_le_bytes)
        .collect();
    let texture = bae_gpu::transfer::create_texture_with_data(
        gpu,
        &wgpu::TextureDescriptor {
            label: Some("bae-render.testing.upload"),
            size: wgpu::Extent3d {
                width: w.max(1),
                height: h.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: crate::pool::POOL_USAGE,
            view_formats: &[],
        },
        &data,
    )?;
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    Ok(GpuImage::new(
        texture,
        view,
        rect,
        ImageAlpha::Premultiplied,
        pixel_scale,
    ))
}

/// Reads an image back as RGBA `f32` in texel order (`texel_size` texels, row
/// major), exactly as stored: premultiplied for working images, straight for
/// [`ImageAlpha::Straight`] sources. Supports RGBA16F, RGBA32F and RGBA8 (unorm).
pub fn read_pixels(gpu: &Arc<GpuContext>, image: &GpuImage) -> Result<Vec<[f32; 4]>, RenderError> {
    let data = bae_gpu::transfer::read_texture(gpu, &image.texture)?;
    let [w, h] = image.texel_size();
    let bpp = (data.bytes_per_row / data.width.max(1)) as usize;
    let mut out = Vec::with_capacity((w * h) as usize);
    for y in 0..h.min(data.height) {
        let row = data.row(y);
        for x in 0..w.min(data.width) as usize {
            let p = &row[x * bpp..(x + 1) * bpp];
            out.push(match data.format {
                wgpu::TextureFormat::Rgba16Float => std::array::from_fn(|c| {
                    half::f16::from_bits(u16::from_le_bytes([p[2 * c], p[2 * c + 1]])).to_f32()
                }),
                wgpu::TextureFormat::Rgba32Float => std::array::from_fn(|c| {
                    f32::from_le_bytes([p[4 * c], p[4 * c + 1], p[4 * c + 2], p[4 * c + 3]])
                }),
                wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => {
                    std::array::from_fn(|c| f32::from(p[c]) / 255.0)
                }
                other => {
                    return Err(RenderError::Other(format!(
                        "read_pixels: unsupported {other:?}"
                    )));
                }
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use bae_model::Time;

    use super::*;

    /// A source that fills its request with a colour (allocating like a real one).
    struct Flat;

    impl LayerSource for Flat {
        fn size(&self) -> [u32; 2] {
            [8, 8]
        }

        fn bounds(&self) -> IRect {
            IRect::new(-4, -4, 4, 4)
        }

        fn content_hash(&self, _: Time) -> u64 {
            0
        }

        fn render(
            &self,
            ctx: &mut EncodeContext<'_>,
            req: &SourceRequest,
        ) -> Result<GpuImage, RenderError> {
            let image = ctx.allocate(req.roi, 1.0 / req.scale)?;
            ctx.encoder()
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &image.view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.5,
                                g: 0.25,
                                b: 0.0,
                                a: 0.5,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
            Ok(image)
        }
    }

    #[test]
    fn renders_sources_and_round_trips_pixels() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let request = SourceRequest {
            roi: IRect::new(-4, -4, 4, 4),
            scale: 2.0,
            time: Time::ZERO,
        };
        let image = render_source(&gpu, &Flat, &request).unwrap();
        assert_eq!(image.rect, IRect::new(-4, -4, 4, 4));
        assert_eq!(image.texel_size(), [16, 16]);
        let px = read_pixels(&gpu, &image).unwrap();
        assert_eq!(px.len(), 256);
        assert_eq!(px[0], [0.5, 0.25, 0.0, 0.5]);

        let input: Vec<[f32; 4]> = (0..12).map(|i| [i as f32 / 16.0, 0.0, 0.0, 1.0]).collect();
        let up = upload(&gpu, IRect::new(10, 20, 14, 23), 1.0, &input).unwrap();
        assert_eq!(read_pixels(&gpu, &up).unwrap(), input);
    }
}
