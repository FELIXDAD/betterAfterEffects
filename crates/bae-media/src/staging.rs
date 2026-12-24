//! Memory the graphics card copies pictures from. BAE's own decoder writes a frame right
//! into it, all its threads at once, and it is used again for the next one: new memory
//! for each is cleared twice (by the system and by wgpu) and then written by one thread,
//! which took as long as decoding: 63 MB for a 4K frame. The textures it is copied to are
//! used again, too.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use bae_gpu::wgpu;
use parking_lot::Mutex;

use crate::gpu::Uploading;
use crate::{MediaError, MediaGpu};

/// What was not used for so long is given back ([`sweep`]).
const RESTED: Duration = Duration::from_secs(5);
/// Bytes that are kept at most.
const KEPT: u64 = 512 << 20;

/// What is there to be used again.
#[derive(Debug, Default)]
pub(crate) struct Staging {
    /// Mapped, oldest first.
    buffers: Mutex<Vec<(wgpu::Buffer, Instant)>>,
    textures: Mutex<Vec<(wgpu::Texture, Instant)>>,
}

static ALL: Mutex<Vec<Weak<Staging>>> = Mutex::new(Vec::new());
/// The system has no memory to spare: nothing is kept ([`sweep`]).
static SHORT: AtomicBool = AtomicBool::new(false);

/// Gives back what nobody uses any more, everything where the system's memory is short.
/// Once a second.
pub(crate) fn sweep() {
    let short = crate::memory::system_pressure() != bae_platform::memory::Pressure::Normal;
    SHORT.store(short, Relaxed);
    let rested = if short { Duration::ZERO } else { RESTED };
    ALL.lock().retain(|staging| {
        let Some(staging) = staging.upgrade() else {
            return false;
        };
        staging.release(rested);
        true
    });
}

impl Staging {
    pub(crate) fn new() -> Arc<Self> {
        let staging = Arc::new(Self::default());
        ALL.lock().push(Arc::downgrade(&staging));
        staging
    }

    fn release(&self, rested: Duration) {
        let old = |used: &Instant| used.elapsed() >= rested;
        self.buffers.lock().retain(|(_, used)| !old(used));
        self.textures.lock().retain(|(_, used)| !old(used));
    }

    fn buffer(&self, bytes: u64) -> Option<wgpu::Buffer> {
        let mut buffers = self.buffers.lock();
        let fits = |size: u64| (bytes..=2 * bytes).contains(&size);
        let at = (buffers.iter().enumerate())
            .filter(|(_, (buffer, _))| fits(buffer.size()))
            .min_by_key(|(_, (buffer, _))| buffer.size())?
            .0;
        Some(buffers.remove(at).0)
    }

    fn keep(&self, buffer: wgpu::Buffer) {
        if SHORT.load(Relaxed) {
            return;
        }
        let mut buffers = self.buffers.lock();
        buffers.push((buffer, Instant::now()));
        let mut bytes: u64 = buffers.iter().map(|(b, _)| b.size()).sum();
        while bytes > KEPT {
            bytes -= buffers.remove(0).0.size();
        }
    }
}

/// Memory for one picture.
pub(crate) struct Pixels {
    buffer: wgpu::Buffer,
    uploading: Uploading,
}

/// Bytes from the beginning of a row to that of the next, for `bytes` of pixels.
pub(crate) fn stride(bytes: u32) -> u32 {
    bytes.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
}

impl Pixels {
    /// Of `bytes`; waits for others where too many are on their way ([`MediaGpu::uploading`]).
    pub(crate) fn new(gpu: &MediaGpu, bytes: u64) -> Result<Self, MediaError> {
        // (And the texture.)
        let uploading = gpu.uploading(2 * bytes)?;
        let buffer = gpu.staging().buffer(bytes).unwrap_or_else(|| {
            let device = gpu.context().device();
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("bae.media.staging"),
                size: bytes.next_multiple_of(1 << 16),
                usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: true,
            })
        });
        Ok(Pixels { buffer, uploading })
    }

    /// The first `bytes`, to be written: whatever was there before is there still.
    pub(crate) fn bytes(&self, bytes: usize) -> Result<wgpu::BufferViewMut, MediaError> {
        let range = self.buffer.slice(..bytes as u64);
        let mapped = range.get_mapped_range_mut();
        mapped.map_err(|e| MediaError::Unsupported(format!("no memory for a picture: {e}")))
    }

    /// Has `planes` of it copied into textures (where each begins, its format, width and
    /// height, rows [`stride`] apart), and `convert` those: that submits what it does.
    pub(crate) fn upload<R, const N: usize>(
        self,
        gpu: &MediaGpu,
        planes: [(u64, wgpu::TextureFormat, u32, u32); N],
        convert: impl FnOnce([&wgpu::TextureView; N]) -> Result<R, MediaError>,
    ) -> Result<R, MediaError> {
        let (ctx, staging) = (gpu.context(), gpu.staging());
        self.buffer.unmap();
        let textures = planes.map(|(_, format, width, height)| {
            let size = wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            };
            let mut textures = staging.textures.lock();
            let same = |(t, _): &(wgpu::Texture, _)| (t.size(), t.format()) == (size, format);
            if let Some(at) = textures.iter().position(same) {
                return textures.swap_remove(at).0;
            }
            drop(textures);
            ctx.device().create_texture(&wgpu::TextureDescriptor {
                label: Some("bae.media.upload"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        });
        let label = Some("bae.media.staging");
        let mut encoder =
            (ctx.device()).create_command_encoder(&wgpu::CommandEncoderDescriptor { label });
        for (texture, (offset, format, width, height)) in textures.iter().zip(planes) {
            let pixel = format.block_copy_size(None).unwrap_or(1);
            let source = wgpu::TexelCopyBufferInfo {
                buffer: &self.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset,
                    bytes_per_row: Some(stride(width * pixel)),
                    rows_per_image: Some(height),
                },
            };
            encoder.copy_buffer_to_texture(source, texture.as_image_copy(), texture.size());
        }
        ctx.queue().submit([encoder.finish()]);
        let views = textures
            .each_ref()
            .map(|t| t.create_view(&Default::default()));
        let converted = convert(views.each_ref());
        // The card does everything in the order it was submitted: the next picture may go
        // into these textures at once, but into the buffer only when this one is out of it.
        let now = Instant::now();
        staging.textures.lock().extend(textures.map(|t| (t, now)));
        let (buffer, staging) = (self.buffer.clone(), Arc::downgrade(staging));
        self.buffer
            .map_async(wgpu::MapMode::Write, .., move |mapped| {
                if let (Ok(()), Some(staging)) = (mapped, staging.upgrade()) {
                    staging.keep(buffer);
                }
            });
        self.uploading.until_done();
        converted
    }
}
