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
/// The most bytes an image an effect asks for may take where the GPU's memory is not known:
/// the largest all GPUs can make, 16384 × 16384 at 32 bits.
const LARGEST: u64 = 4 << 30;

/// With [`TexturePool::set_reuse_larger`], a free texture of another size is
/// reused up to this many times the area asked for (the smallest that fits);
/// beyond, a new one is made.
const MAX_REUSE_AREA: u64 = 2;
/// Frames an idle texture survives.
const MAX_IDLE_FRAMES: u64 = 120;

/// While frames are continuous, what one of the last frames used is likely to
/// be needed again: layers that move or grow a little ask for another size
/// every few frames. (A comp of 600 draws made 170 textures a frame with only
/// the last frame's kept, 60 with four frames', 8 with sixteen.)
const WORKING_FRAMES: u64 = 16;

/// A texture of more bytes than this (700 × 700 at 16 bits per channel) takes longer to draw
/// into than to make, and few of them take all the memory there is.
const LARGE: u64 = 4 << 20;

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
    /// The most bytes allocated at one time since the pool was made.
    pub most: u64,
}

/// The pool.
pub struct TexturePool {
    slots: Vec<Slot>,
    frame: u64,
    idle_budget: u64,
    /// See [`Self::set_working_budget`].
    working_budget: u64,
    /// See [`Self::set_largest`].
    largest: u64,
    created: u64,
    /// Frames are coming one after another: the last frame's textures count
    /// as in use ([`Self::set_continuous`]).
    continuous: bool,
    /// Larger free textures are handed out too ([`Self::set_reuse_larger`]).
    reuse_larger: bool,
    /// See [`Self::set_most`].
    most: Option<u64>,
    /// Bytes dropped to stay below it ([`Self::take_dropped`]).
    dropped: u64,
    /// See [`PoolStats::most`].
    peak: u64,
}

impl std::fmt::Debug for TexturePool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TexturePool")
            .field("stats", &self.stats())
            .finish()
    }
}

pub(crate) fn bucket(v: u32) -> u32 {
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
            working_budget: 0,
            largest: LARGEST,
            created: 0,
            continuous: false,
            reuse_larger: false,
            most: None,
            dropped: 0,
            peak: 0,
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
            most: self.peak,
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

    /// [`Self::acquire`] for compute shaders to write: R16F too, on a GPU that
    /// can ([`bae_gpu::GpuCapabilities::r16f_storage`]; the caller has asked).
    /// Masks are of that format without: those are only drawn into.
    pub(crate) fn acquire_written(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        rect: IRect,
        pixel_scale: f64,
    ) -> Result<GpuImage, RenderError> {
        let texels = crate::source::texels_for(rect, pixel_scale);
        let written = format == wgpu::TextureFormat::R16Float;
        self.acquire_as(
            device,
            format,
            POOL_USAGE,
            written,
            rect,
            pixel_scale,
            texels,
        )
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

    /// A texture to draw into in the same pass as `target`: exactly as large,
    /// which [`Self::acquire`] is not where it may reuse a larger one.
    pub fn acquire_beside(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        target: &GpuImage,
    ) -> Result<GpuImage, RenderError> {
        let larger = std::mem::replace(&mut self.reuse_larger, false);
        let texels = target.texture_size();
        let image = self.acquire_texels(device, format, target.rect, target.pixel_scale, texels);
        self.reuse_larger = larger;
        image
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
        self.acquire_as(device, format, usage, false, rect, pixel_scale, texels)
    }

    /// `written`: with storage access also where core WebGPU has none.
    #[allow(clippy::too_many_arguments)]
    fn acquire_as(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        usage: wgpu::TextureUsages,
        written: bool,
        rect: IRect,
        pixel_scale: f64,
        texels: [u32; 2],
    ) -> Result<GpuImage, RenderError> {
        // Mask formats (R16F, RG16F) have no storage access in core WebGPU.
        let mut allowed = format
            .guaranteed_format_features(device.features())
            .allowed_usages;
        allowed.set(
            wgpu::TextureUsages::STORAGE_BINDING,
            written || allowed.contains(wgpu::TextureUsages::STORAGE_BINDING),
        );
        let usage = usage & allowed;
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
        let mut size = [bucket(w).min(limit), bucket(h).min(limit)];
        // Tests: a new texture, with something in it.
        let leftovers = crate::testing::leftovers();
        if leftovers.is_some() && self.reuse_larger {
            size = size.map(|s| (s + BUCKET).min(limit));
        }
        let frame = self.frame;
        let reusable = match leftovers {
            None if crate::testing::refuses_textures() => None,
            None => self.reusable(format, usage, size),
            Some(_) => None,
        };
        let slot = match reusable {
            Some(i) => &mut self.slots[i],
            None => {
                let bytes = u64::from(size[0]) * u64::from(size[1]) * bytes_per_texel(format);
                self.make_room(bytes);
                let faults = bae_gpu::Faults::begin();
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
                crate::testing::refuse_texture_memory();
                // One that could not be made is not kept: whoever got it next would draw
                // into nothing, and nobody would hear of it.
                if faults.any() {
                    return Err(crate::renderer::no_memory());
                }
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
                    bytes,
                });
                let all = self.slots.iter().map(|s| s.bytes).sum();
                self.peak = self.peak.max(all);
                self.slots.last_mut().expect("just pushed")
            }
        };
        if let Some(leftovers) = leftovers {
            leftovers.fill(&slot.texture);
        }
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

    /// How many bytes of what the frames before the last used stay, too, while
    /// frames are continuous ([`WORKING_FRAMES`]).
    pub fn set_working_budget(&mut self, bytes: u64) {
        self.working_budget = bytes;
    }

    /// The most bytes an image an effect asks for may take. One that enlarges its layer a
    /// hundredfold and one after it that has to see all of that ask for more than there is.
    pub fn set_largest(&mut self, bytes: u64) {
        self.largest = bytes;
    }

    /// Whether an effect may have such an image ([`Self::set_largest`]). Comps and layers
    /// may be as large as the GPU makes them.
    pub fn room(
        &self,
        format: wgpu::TextureFormat,
        rect: IRect,
        pixel_scale: f64,
    ) -> Result<(), RenderError> {
        let [width, height] = crate::source::texels_for(rect, pixel_scale);
        let bytes = u64::from(width) * u64::from(height) * bytes_per_texel(format);
        match bytes <= self.largest {
            true => Ok(()),
            false => Err(RenderError::TooMuch {
                width,
                height,
                bytes,
            }),
        }
    }

    /// Drops textures idle for too long and idle textures beyond the idle
    /// budget (least recently used first). The textures the last frame used
    /// are not held to the idle budget, and while frames are continuous not
    /// to the GPU budget shared with the frame caches either (nor those of a
    /// few frames before, up to the working budget); every other idle texture
    /// is counted there and dropped when it does not fit.
    fn fit(&mut self) {
        let mut free: Vec<usize> = (0..self.slots.len())
            .filter(|&i| self.slots[i].is_free())
            .collect();
        free.sort_by_key(|&i| std::cmp::Reverse(self.slots[i].last_used));
        let mut working = self.working_budget;
        // Final output only takes textures of the very same size. Of large ones, as layers that
        // move leave them every frame, it keeps as much again as the last frame used: two
        // extruded texts left a gigabyte nobody asked for again, and an export was not faster
        // for it.
        let mut large = u64::MAX;
        if self.is_output() {
            let last = |s: &&Slot| self.frame - s.last_used <= 1;
            let used: u64 = self.slots.iter().filter(last).map(|s| s.bytes).sum();
            large = used.max(self.idle_budget);
        }
        let mut idle = self.idle_budget;
        // Once something does not fit nothing older stays.
        let take = |left: &mut u64, bytes: u64| {
            let fits = bytes <= *left;
            *left = if fits { *left - bytes } else { 0 };
            fits
        };
        let mut gone = vec![false; self.slots.len()];
        for i in free {
            let s = &mut self.slots[i];
            let ago = self.frame - s.last_used;
            let last = ago <= 1;
            let kept = |working: &mut u64, large: &mut u64| {
                (s.bytes <= LARGE || take(large, s.bytes)) && take(working, s.bytes)
            };
            let lately = ago <= WORKING_FRAMES;
            if self.continuous && (last || lately && kept(&mut working, &mut large)) {
                s.idle_charge = None;
                continue;
            }
            if ago > MAX_IDLE_FRAMES || !last && !take(&mut idle, s.bytes) {
                gone[i] = true;
                continue;
            }
            if s.idle_charge.is_none() {
                s.idle_charge = crate::cache::RetainedGpuBytes::claim(s.bytes);
            }
            gone[i] = s.idle_charge.is_none() || !crate::cache::RetainedGpuBytes::within_budget();
        }
        let mut gone = gone.into_iter();
        self.slots.retain(|_| !gone.next().unwrap_or(false));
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

    /// While a frame is drawn in parts: a new texture takes the place of free
    /// ones once there are more than `bytes` of all.
    pub(crate) fn set_most(&mut self, bytes: Option<u64>) {
        self.most = bytes;
    }

    /// What a frame drawn in parts may keep besides what a part takes, for the
    /// frame after it. Where every layer has a size of its own nothing is used
    /// twice in one frame, and making textures anew takes longer than drawing
    /// into them: final output, which reuses only the same size, keeps up to
    /// half of the GPU memory for that (`limit`: what BAE may use). So does a
    /// frame that cannot wait until what it gave up is free.
    ///
    /// `shared`: a GPU without memory of its own takes it from everything else in the
    /// machine, which has so much. An eighth of that is as fast there.
    pub(crate) fn spare(&self, limit: u64, may_wait: bool, shared: Option<u64>) -> u64 {
        match (self.continuous, self.reuse_larger) {
            _ if !may_wait => limit / 2,
            (false, _) => 0,
            (true, true) => self.working_budget,
            (true, false) if self.working_budget == 0 => 0,
            (true, false) => shared.map_or(limit, |all| all / 4).min(limit) / 2,
        }
    }

    /// Frames of final output are coming one after another.
    pub(crate) fn is_output(&self) -> bool {
        self.continuous && !self.reuse_larger
    }

    /// Bytes of the textures dropped for new ones since the last call. The
    /// GPU has them until it is done with what it was given.
    pub(crate) fn take_dropped(&mut self) -> u64 {
        std::mem::take(&mut self.dropped)
    }

    /// Drops free textures so that `new` bytes more stay within
    /// [`Self::set_most`]: first what no frame used lately, then the newest.
    /// Frames ask for the same sizes in the same order, and what the first
    /// layers used is needed again first.
    fn make_room(&mut self, new: u64) {
        let Some(most) = self.most else { return };
        let mut bytes: u64 = self.slots.iter().map(|s| s.bytes).sum();
        while bytes + new > most {
            let old = |s: &Slot| self.frame - s.last_used > 1;
            let Some(i) = (0..self.slots.len())
                .filter(|&i| self.slots[i].is_free())
                .max_by_key(|&i| (old(&self.slots[i]), i))
            else {
                return;
            };
            let gone = self.slots.remove(i);
            bytes -= gone.bytes;
            self.dropped += gone.bytes;
        }
    }

    /// Drops every free texture.
    pub fn trim(&mut self) {
        self.slots.retain(|s| !s.is_free());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever draws a frame again would get it next, draw into nothing and hear of no error.
    #[test]
    fn a_texture_there_was_no_memory_for_is_not_kept() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let mut pool = TexturePool::new(u64::MAX);
        let mut acquire = || {
            let rect = IRect::from_size(64, 64);
            pool.acquire(gpu.device(), wgpu::TextureFormat::Rgba16Float, rect, 1.0)
        };
        crate::testing::refuse_textures(1);
        assert!(matches!(acquire(), Err(RenderError::NoMemory(_))));
        acquire().unwrap();
        assert_eq!((pool.stats().textures, pool.stats().created), (1, 1));
    }

    /// Layers that move ask for other large sizes every frame, and final output takes only the
    /// very same: it does not fill the memory with them. Small ones stay, as many as before.
    #[test]
    fn final_output_keeps_large_textures_for_a_frame_or_two() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let device = gpu.device();
        let format = wgpu::TextureFormat::Rgba16Float;
        let mut pool = TexturePool::new(0);
        pool.set_working_budget(1 << 30);
        pool.set_continuous(true);
        let mut most = 0;
        for frame in 0..14 {
            for [width, height] in [[1024 + 64 * frame, 1024], [64 + 64 * frame, 64]] {
                let rect = IRect::from_size(width, height);
                pool.acquire(device, format, rect, 1.0).unwrap();
            }
            pool.end_frame();
            most = most.max(pool.stats().bytes);
        }
        let small = pool.slots.iter().filter(|s| s.bytes <= LARGE).count();
        assert_eq!(small, 14);
        assert!(pool.slots.len() - small <= 3, "{}", pool.slots.len());
        // One of the last is some 15 MB.
        assert!(most < 60 << 20, "{most}");
    }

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

    /// Images that change size every frame, a few sizes in turn: while frames
    /// are continuous each is made once, within the working budget.
    #[test]
    fn sizes_that_come_again_are_not_made_again() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let device = gpu.device();
        let format = wgpu::TextureFormat::Rgba16Float;
        let frames = |pool: &mut TexturePool| {
            let before = pool.stats().created;
            for frame in 0..24 {
                let size = 64 * (1 + frame % 6);
                let image = pool.acquire(device, format, IRect::from_size(size, 64), 1.0);
                drop(image.unwrap());
                pool.end_frame();
            }
            pool.stats().created - before
        };
        let mut pool = TexturePool::new(0);
        assert_eq!(frames(&mut pool), 24, "one by one");
        pool.set_continuous(true);
        assert_eq!(frames(&mut pool), 24, "no budget for them");
        pool.set_working_budget(u64::MAX);
        assert_eq!(frames(&mut pool), 5, "the last size is still there");
        // Room for the two newest.
        pool.set_working_budget(8 * 64 * 64 * (6 + 5));
        pool.end_frame();
        assert_eq!(pool.stats().textures, 2);
        pool.set_continuous(false);
        assert_eq!(pool.stats().textures, 0);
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

    /// The model pass draws colour and depth at once: a larger free texture
    /// for one of them alone would not fit the other (a GPU error, which ends
    /// the app).
    #[test]
    fn textures_of_one_pass_are_as_large_as_each_other() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let device = gpu.device();
        let (color, depth) = (
            wgpu::TextureFormat::Rgba16Float,
            wgpu::TextureFormat::R32Float,
        );
        let mut pool = TexturePool::new(u64::MAX);
        pool.set_reuse_larger(true);
        let rect = IRect::from_size(320, 384);
        for larger in [color, depth] {
            let free = pool.acquire(device, larger, IRect::from_size(384, 384), 1.0);
            drop(free.unwrap());
            let target = pool.acquire(device, color, rect, 1.0).unwrap();
            let beside = pool.acquire_beside(device, depth, &target).unwrap();
            assert_eq!(beside.texture_size(), target.texture_size());
            assert_eq!(beside.rect, rect);
        }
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
