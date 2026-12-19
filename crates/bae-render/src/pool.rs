//! Texture pool: reuses working textures within and across frames.
//!
//! Sizes are bucketed (multiples of 64 texels) so slightly different ROIs reuse
//! the same allocation. For an interactive preview a free texture somewhat
//! larger than asked for is taken too when none has the bucketed size
//! ([`TexturePool::set_reuse_larger`]): working images whose size follows
//! something moving (a turning layer's bounds) then keep reusing the textures
//! of the frames before. Images address their texels from the texture's
//! corner up to [`GpuImage::texel_size`]; the rest of the texture is never
//! read. A texture is free when no [`GpuImage`] clone refers to it
//! any more (each image carries a lease token; the pool checks the token's
//! reference count), so the executor frees intermediates simply by dropping them,
//! and a frame kept in the frame cache stays allocated.

use std::sync::Arc;

use bae_gpu::wgpu;

use crate::error::RenderError;
use crate::geom::IRect;
use crate::source::{GpuImage, ImageAlpha};

/// Usage of every pooled texture.
pub const POOL_USAGE: wgpu::TextureUsages = wgpu::TextureUsages::RENDER_ATTACHMENT
    .union(wgpu::TextureUsages::TEXTURE_BINDING)
    .union(wgpu::TextureUsages::STORAGE_BINDING)
    .union(wgpu::TextureUsages::COPY_SRC)
    .union(wgpu::TextureUsages::COPY_DST);

const BUCKET: u32 = 64;
/// With [`TexturePool::set_reuse_larger`], a free texture of another size is
/// reused up to this many times the area asked for (the smallest that fits);
/// beyond, a new one is made.
const MAX_REUSE_AREA: u64 = 2;
/// Frames an idle texture survives.
const MAX_IDLE_FRAMES: u64 = 120;

struct Slot {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
    size: [u32; 2],
    token: Arc<()>,
    last_used: u64,
    bytes: u64,
    idle_charge: Option<crate::cache::RetainedGpuBytes>,
}

impl Slot {
    fn is_free(&self) -> bool {
        Arc::strong_count(&self.token) == 1
    }
}

/// Pool statistics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoolStats {
    /// Textures allocated (free or in use).
    pub textures: usize,
    /// Bytes allocated.
    pub bytes: u64,
    /// Bytes of textures currently in use.
    pub bytes_in_use: u64,
    /// Textures created since the pool was made.
    pub created: u64,
}

/// The pool.
pub struct TexturePool {
    slots: Vec<Slot>,
    frame: u64,
    idle_budget: u64,
    created: u64,
    /// Frames are coming one after another: the last frame's textures count
    /// as in use ([`Self::set_continuous`]).
    continuous: bool,
    /// Larger free textures are handed out too ([`Self::set_reuse_larger`]).
    reuse_larger: bool,
}

impl std::fmt::Debug for TexturePool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TexturePool")
            .field("stats", &self.stats())
            .finish()
    }
}

fn bucket(v: u32) -> u32 {
    v.max(1).div_ceil(BUCKET) * BUCKET
}

fn bytes_per_texel(format: wgpu::TextureFormat) -> u64 {
    u64::from(format.block_copy_size(None).unwrap_or(8))
}

impl TexturePool {
    /// A pool keeping at most `idle_budget` bytes of unused textures.
    pub fn new(idle_budget: u64) -> Self {
        Self {
            slots: Vec::new(),
            frame: 0,
            idle_budget,
            created: 0,
            continuous: false,
            reuse_larger: false,
        }
    }

    /// Statistics.
    pub fn stats(&self) -> PoolStats {
        PoolStats {
            textures: self.slots.len(),
            bytes: self.slots.iter().map(|s| s.bytes).sum(),
            bytes_in_use: self
                .slots
                .iter()
                .filter(|s| !s.is_free())
                .map(|s| s.bytes)
                .sum(),
            created: self.created,
        }
    }

    /// An image covering `rect` (pixels of its space) at `pixel_scale` pixels
    /// per texel. The texture may be larger than needed; contents are undefined.
    pub fn acquire(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        rect: IRect,
        pixel_scale: f64,
    ) -> Result<GpuImage, RenderError> {
        let texels = crate::source::texels_for(rect, pixel_scale);
        self.acquire_texels(device, format, rect, pixel_scale, texels)
    }

    /// Like [`Self::acquire`] for a texture only drawn into by render passes
    /// (and read, copied): without storage access the GPU may keep it
    /// compressed (Apple GPUs compress such render targets losslessly), which
    /// saves most of the memory traffic of mostly empty composites.
    pub fn acquire_target(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        rect: IRect,
        pixel_scale: f64,
    ) -> Result<GpuImage, RenderError> {
        let texels = crate::source::texels_for(rect, pixel_scale);
        let usage = POOL_USAGE - wgpu::TextureUsages::STORAGE_BINDING;
        self.acquire_with(device, format, usage, rect, pixel_scale, texels)
    }

    /// Like [`Self::acquire`] with an explicit texel count (buffers whose x and y
    /// scales differ, such as reduced mask rasters; `pixel_scale` is then only
    /// informative).
    pub fn acquire_texels(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        rect: IRect,
        pixel_scale: f64,
        texels: [u32; 2],
    ) -> Result<GpuImage, RenderError> {
        self.acquire_with(device, format, POOL_USAGE, rect, pixel_scale, texels)
    }

    fn acquire_with(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        usage: wgpu::TextureUsages,
        rect: IRect,
        pixel_scale: f64,
        texels: [u32; 2],
    ) -> Result<GpuImage, RenderError> {
        // Mask formats (R16F, RG16F) have no storage access in core WebGPU.
        let usage = usage
            & format
                .guaranteed_format_features(device.features())
                .allowed_usages;
        let limit = device.limits().max_texture_dimension_2d;
        let [w, h] = texels;
        let (w, h) = (w.max(1), h.max(1));
        if w > limit || h > limit {
            return Err(RenderError::TooLarge {
                width: w,
                height: h,
                limit,
            });
        }
        let size = [bucket(w).min(limit), bucket(h).min(limit)];
        let frame = self.frame;
        let slot = match self.reusable(format, usage, size) {
            Some(i) => &mut self.slots[i],
            None => {
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("bae-render.pool"),
                    size: wgpu::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                });
                let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                self.created += 1;
                self.slots.push(Slot {
                    texture,
                    view,
                    format,
                    usage,
                    size,
                    token: Arc::new(()),
                    last_used: frame,
                    idle_charge: None,
                    bytes: u64::from(size[0]) * u64::from(size[1]) * bytes_per_texel(format),
                });
                self.slots.last_mut().expect("just pushed")
            }
        };
        slot.idle_charge = None;
        slot.last_used = frame;
        Ok(GpuImage::pooled(
            slot.texture.clone(),
            slot.view.clone(),
            rect,
            ImageAlpha::Premultiplied,
            pixel_scale,
            slot.token.clone(),
        ))
    }

    /// The free texture to hand out for `size` (bucketed): one of that size,
    /// else, with [`Self::set_reuse_larger`], the smallest at least as wide
    /// and as tall, up to [`MAX_REUSE_AREA`] times the area.
    fn reusable(
        &self,
        format: wgpu::TextureFormat,
        usage: wgpu::TextureUsages,
        size: [u32; 2],
    ) -> Option<usize> {
        let area = |s: [u32; 2]| u64::from(s[0]) * u64::from(s[1]);
        let limit = area(size) * MAX_REUSE_AREA;
        let mut best: Option<(usize, u64)> = None;
        for (i, s) in self.slots.iter().enumerate() {
            if s.format != format || s.usage != usage || !s.is_free() {
                continue;
            }
            if s.size == size {
                return Some(i);
            }
            let a = area(s.size);
            if self.reuse_larger
                && s.size[0] >= size[0]
                && s.size[1] >= size[1]
                && a <= limit
                && best.is_none_or(|(_, b)| a < b)
            {
                best = Some((i, a));
            }
        }
        best.map(|(i, _)| i)
    }

    /// Ends a frame: drops textures idle for too long and idle textures beyond
    /// the budgets ([`Self::set_continuous`]).
    pub fn end_frame(&mut self) {
        self.frame += 1;
        self.fit();
    }

    /// While frames come one after another (export, playback, RAM preview)
    /// the textures the last frame used count as in use, outside every budget:
    /// the next frame needs the same again, and dropping them would make every
    /// frame allocate (and clear) its working set anew. Turning it off (the
    /// renders stop) holds them to the budgets again at once.
    pub fn set_continuous(&mut self, continuous: bool) {
        self.continuous = continuous;
        if !continuous {
            self.fit();
        }
    }

    /// Drops textures idle for too long and idle textures beyond the idle
    /// budget (least recently used first). The textures the last frame used
    /// are not held to the idle budget, and while frames are continuous not
    /// to the GPU budget shared with the frame caches either; every other idle
    /// texture is counted there and dropped when it does not fit.
    fn fit(&mut self) {
        let frame = self.frame;
        let last = frame.checked_sub(1);
        self.slots
            .retain(|s| !s.is_free() || frame - s.last_used <= MAX_IDLE_FRAMES);
        let spare = |s: &Slot| s.is_free() && Some(s.last_used) != last;
        let mut idle: u64 = self
            .slots
            .iter()
            .filter(|s| spare(s))
            .map(|s| s.bytes)
            .sum();
        while idle > self.idle_budget {
            let Some((i, _)) = self
                .slots
                .iter()
                .enumerate()
                .filter(|(_, s)| spare(s))
                .min_by_key(|(_, s)| s.last_used)
            else {
                break;
            };
            idle -= self.slots.swap_remove(i).bytes;
        }
        let continuous = self.continuous;
        self.slots.retain_mut(|s| {
            if !s.is_free() {
                return true;
            }
            if continuous && Some(s.last_used) == last {
                s.idle_charge = None;
                return true;
            }
            if s.idle_charge.is_none() {
                s.idle_charge = crate::cache::RetainedGpuBytes::claim(s.bytes);
            }
            s.idle_charge.is_some() && crate::cache::RetainedGpuBytes::within_budget()
        });
    }

    /// An interactive preview (the viewer, playback) takes a free texture
    /// larger than asked for when none has the bucketed size, up to
    /// [`MAX_REUSE_AREA`] times the area: frames whose working images change
    /// size a little every frame (a turning layer's bounds) then make almost
    /// no new textures. Nothing reads the extra texels, but bilinear sampling
    /// scales sample positions by the texture's size, so a few pixels round
    /// differently than on a texture of the bucketed size (well under one
    /// 8-bit step). Final output (export, the render queue) leaves it off:
    /// a frame renders the same bytes whatever the pool holds.
    pub fn set_reuse_larger(&mut self, on: bool) {
        self.reuse_larger = on;
    }

    /// Changes how many idle bytes are kept (from the next frame's end).
    pub fn set_idle_budget(&mut self, bytes: u64) {
        self.idle_budget = bytes;
    }

    /// Drops every free texture.
    pub fn trim(&mut self) {
        self.slots.retain(|s| !s.is_free());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The textures a frame used are there for the next frame even beyond the
    /// idle budget; render targets and storage textures are kept apart.
    #[test]
    fn working_set_stays_for_the_next_frame() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let device = gpu.device();
        let format = wgpu::TextureFormat::Rgba16Float;
        let rect = IRect::from_size(1920, 1080);
        for continuous in [false, true] {
            let mut pool = TexturePool::new(0);
            pool.set_continuous(continuous);
            for frame in 0..3 {
                let a = pool.acquire_target(device, format, rect, 1.0).unwrap();
                let b = pool.acquire(device, format, rect, 1.0).unwrap();
                drop((a, b));
                pool.end_frame();
                assert_eq!(pool.stats().created, 2, "frame {frame}");
            }
            pool.set_continuous(false);
            pool.end_frame();
            assert_eq!(pool.stats().textures, 0, "an unused frame later");
        }
    }

    /// For a preview, without a texture of the bucketed size the smallest
    /// free one that fits is reused, up to twice the area; never one in use,
    /// too narrow or of another format. Final output takes only the bucketed
    /// size.
    #[test]
    fn a_larger_free_texture_is_reused() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let device = gpu.device();
        let format = wgpu::TextureFormat::Rgba16Float;
        let mut pool = TexturePool::new(u64::MAX);
        pool.set_reuse_larger(true);
        let take = |pool: &mut TexturePool, w: u32, h: u32| {
            pool.acquire(device, format, IRect::from_size(w, h), 1.0)
                .unwrap()
        };
        let sizes = [[768, 768], [896, 832], [1024, 1024], [2048, 2048]];
        let images: Vec<_> = sizes.iter().map(|&[w, h]| take(&mut pool, w, h)).collect();
        drop(images);
        pool.end_frame();
        assert_eq!(pool.stats().created, 4);
        // 830 × 830 buckets to 832 × 832: 896 × 832 is the smallest that fits.
        let a = take(&mut pool, 830, 830);
        assert_eq!(a.texture_size(), [896, 832]);
        assert_eq!(a.texel_size(), [830, 830]);
        // The next smallest fitting one; 2048² is more than twice the area.
        let b = take(&mut pool, 830, 830);
        assert_eq!(b.texture_size(), [1024, 1024]);
        let c = take(&mut pool, 830, 830);
        assert_eq!(c.texture_size(), [832, 832], "a new one");
        // An exact size wins over a smaller larger one.
        drop((a, b, c));
        let d = take(&mut pool, 768, 760);
        assert_eq!(d.texture_size(), [768, 768]);
        // Too narrow, another format: new textures.
        let e = take(&mut pool, 900, 700);
        assert_eq!(e.texture_size(), [1024, 1024]);
        let f = pool
            .acquire(
                device,
                wgpu::TextureFormat::Rgba8Unorm,
                IRect::from_size(800, 800),
                1.0,
            )
            .unwrap();
        assert_eq!(f.texture_size(), [832, 832]);
        assert_eq!(pool.stats().created, 6);
        // Off (final output): only the bucketed size.
        drop((d, e, f));
        pool.set_reuse_larger(false);
        let g = take(&mut pool, 830, 830);
        assert_eq!(g.texture_size(), [832, 832]);
        let h = take(&mut pool, 830, 830);
        assert_eq!(h.texture_size(), [832, 832], "not 896 × 832");
        assert_eq!(pool.stats().created, 7);
    }

    #[test]
    fn buckets() {
        assert_eq!(bucket(1), 64);
        assert_eq!(bucket(64), 64);
        assert_eq!(bucket(65), 128);
        assert_eq!(bucket(1920), 1920);
        assert_eq!(bucket(1080), 1088);
    }
}
