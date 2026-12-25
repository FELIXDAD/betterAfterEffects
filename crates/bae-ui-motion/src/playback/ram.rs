//! Display-ready preview frames in system memory. Transfers run on playback
//! workers. The timeline and the UI thread only look up keys and show textures.

use super::{Picture, Slot, Spares};
use bae_gpu::transfer::{self, ImageData, TextureRegion};
use bae_gpu::{GpuContext, GpuError, viewport::ViewportTextureRegistry, wgpu};
use bae_render::cache::Taken;
use bae_render::{GpuImage, IRect, ImageAlpha, OutputTarget};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};

/// A frame's pixels, given back to the system on a thread of their own: that
/// takes Windows milliseconds for each 4K frame, and a smaller budget drops
/// a hundred at once, which stopped the window for 0.4 s.
pub(super) struct Pixels(Option<Arc<ImageData>>);

/// Bytes dropped and not given back yet.
static FREEING: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// This is that thread.
    static FREES: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn freeing() -> u64 {
    FREEING.load(Ordering::Relaxed)
}

fn give_back(what: Box<dyn Send>, bytes: u64) {
    type Gone = (Box<dyn Send>, u64);
    static FREE: OnceLock<Option<Sender<Gone>>> = OnceLock::new();
    let free = FREE.get_or_init(|| {
        let (send, receive) = channel::<Gone>();
        let run = move || {
            FREES.set(true);
            for (what, bytes) in receive {
                drop(what);
                FREEING.fetch_sub(bytes, Ordering::Relaxed);
            }
        };
        let thread = std::thread::Builder::new().name("bae-preview-free".into());
        thread.spawn(run).is_ok().then_some(send)
    });
    FREEING.fetch_add(bytes, Ordering::Relaxed);
    if free.as_ref().is_none_or(|f| f.send((what, bytes)).is_err()) {
        FREEING.fetch_sub(bytes, Ordering::Relaxed);
    }
}

/// Drops frames taken out of a cache on that thread, with the lists they were
/// in: 100 000 of them take tens of milliseconds.
pub(super) fn free(frames: Taken<Arc<RamFrame>>) {
    let bytes = frames.bytes;
    if !frames.is_empty() {
        give_back(Box::new(frames), bytes);
    }
}

/// [`free`] for display textures (their bytes are the GPU's).
pub(super) fn free_slots(slots: Taken<Arc<Slot>>) {
    if !slots.is_empty() {
        give_back(Box::new(slots), 0);
    }
}

impl Pixels {
    fn new(image: ImageData) -> Self {
        Pixels(Some(Arc::new(image)))
    }

    pub(super) fn share(&self) -> Arc<ImageData> {
        self.0.clone().expect("there until dropped")
    }
}

impl std::ops::Deref for Pixels {
    type Target = ImageData;
    fn deref(&self) -> &ImageData {
        self.0.as_ref().expect("there until dropped")
    }
}

impl Drop for Pixels {
    fn drop(&mut self) {
        if let Some(image) = self.0.take()
            && !FREES.get()
        {
            let bytes = image.data.len() as u64;
            give_back(Box::new(image), bytes);
        }
    }
}

pub(super) struct RamFrame {
    pub(super) pixels: Pixels,
    rect: IRect,
    errors: Vec<bae_anim::AttrError>,
    channels: Option<Arc<crate::gpu_preview::ChannelFrame>>,
    // Scopes sample the working-space image before the display transform.
    working: Option<(ImageData, ImageAlpha, f64, IRect)>,
}

/// Returned by the cache worker for a later frame. Idle staging is charged
/// against the GPU budget. In-flight copies are bounded by the render queue.
type Buffer = (wgpu::Buffer, bae_render::cache::RetainedGpuBytes);

#[derive(Default)]
pub(super) struct Buffers {
    display: Option<Buffer>,
    working: Option<Buffer>,
}

pub(super) struct Pending {
    display: transfer::PendingReadback,
    working: Option<transfer::PendingReadback>,
}

impl Pending {
    /// Submit both copies together; mapping and packing happen off the render
    /// thread while the GPU is free to copy another frame.
    pub(super) fn start(gpu: &GpuContext, slot: &Slot, buffers: Buffers) -> Result<Self, GpuError> {
        let mut encoder = gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("bae-preview.readback"),
            });
        let mut record = |texture: &wgpu::Texture, buffer: Option<Buffer>| {
            transfer::TextureReadback::record_reusing(
                gpu,
                &mut encoder,
                texture,
                TextureRegion::full(texture),
                buffer.map(|(buf, _)| buf),
            )
        };
        let display = record(&slot.texture, buffers.display)?;
        let working = slot
            .source
            .as_ref()
            .map(|s| record(&s.texture, buffers.working))
            .transpose()?;
        gpu.queue().submit([encoder.finish()]);
        Ok(Self {
            display: display.map(),
            working: working.map(transfer::TextureReadback::map),
        })
    }

    /// The frame in RAM, or `None` when the system has no memory left for it
    /// (the frame is still shown; caching stops instead of failing).
    pub(super) fn finish(
        self,
        gpu: &GpuContext,
        slot: &Slot,
    ) -> Result<(Option<RamFrame>, Buffers), GpuError> {
        let mut buffers = Buffers::default();
        let finish = |pending: transfer::PendingReadback,
                      texture: &wgpu::Texture,
                      spare: &mut Option<Buffer>| {
            let mapped = pending.wait_mapped(gpu)?;
            let (width, height, format) = (texture.width(), texture.height(), texture.format());
            let bytes_per_row =
                width * transfer::bytes_per_pixel(format).expect("validated by readback");
            let data = mapped.with_rows(|rows, stride| {
                let len = bytes_per_row as usize;
                let mut data = Vec::new();
                data.try_reserve_exact(len * height as usize).ok()?;
                for row in rows.chunks(stride).take(height as usize) {
                    data.extend_from_slice(&row[..len]);
                }
                Some(data)
            })?;
            let buffer = mapped.into_buffer();
            *spare = bae_render::cache::RetainedGpuBytes::claim(buffer.size())
                .map(|charge| (buffer, charge));
            Ok::<_, GpuError>(data.map(|data| ImageData {
                width,
                height,
                format,
                bytes_per_row,
                data,
            }))
        };
        let pixels = finish(self.display, &slot.texture, &mut buffers.display)?;
        let working = self
            .working
            .zip(slot.source.as_ref())
            .map(|(copy, s)| {
                finish(copy, &s.texture, &mut buffers.working)
                    .map(|data| data.map(|data| (data, s.alpha, s.pixel_scale, s.rect)))
            })
            .transpose()?;
        let frame = match (pixels, working) {
            (Some(pixels), Some(Some(working))) => Some((pixels, Some(working))),
            (Some(pixels), None) => Some((pixels, None)),
            _ => None,
        };
        if frame.is_none() {
            tracing::warn!("RAM preview: no memory left for another frame");
        }
        Ok((
            frame.map(|(pixels, working)| RamFrame {
                pixels: Pixels::new(pixels),
                rect: slot.rect,
                errors: slot.errors.clone(),
                channels: slot.channels.clone(),
                working,
            }),
            buffers,
        ))
    }
}

impl RamFrame {
    /// Tests: a row of white pixels.
    #[cfg(test)]
    pub(super) fn of(pixels: u32) -> Self {
        let image = ImageData {
            width: pixels,
            height: 1,
            format: wgpu::TextureFormat::Rgba8Unorm,
            bytes_per_row: pixels * 4,
            data: vec![255; pixels as usize * 4],
        };
        Self {
            pixels: Pixels::new(image),
            rect: IRect::new(0, 0, 1, 1),
            errors: Vec::new(),
            channels: None,
            working: None,
        }
    }

    /// A disk hit already has tightly packed display pixels in RAM.
    pub(super) fn from_disk(slot: &Slot, data: Vec<u8>) -> Self {
        let width = slot.texture.width();
        Self {
            pixels: Pixels::new(ImageData {
                width,
                height: slot.texture.height(),
                format: slot.texture.format(),
                bytes_per_row: width * 4,
                data,
            }),
            rect: slot.rect,
            errors: slot.errors.clone(),
            channels: None,
            working: None,
        }
    }

    pub(super) fn bytes(&self) -> u64 {
        self.pixels.data.len() as u64
            + self
                .working
                .as_ref()
                .map_or(0, |(image, ..)| image.data.len() as u64)
            + self
                .channels
                .as_ref()
                .map_or(0, |c| c.layers.values().map(|l| l.pick_bytes()).sum())
    }

    /// The frame at `time`, uploaded as `picture`.
    pub(super) fn slot(&self, time: bae_model::Time, picture: Arc<Picture>) -> Arc<Slot> {
        Arc::new(Slot {
            time,
            errors: self.errors.clone(),
            same_as: None,
            picture,
        })
    }

    pub(super) fn upload(
        &self,
        gpu: &GpuContext,
        registry: &Arc<ViewportTextureRegistry>,
        spares: &Arc<Mutex<Spares>>,
        time: bae_model::Time,
    ) -> Result<Arc<Slot>, String> {
        let size = [self.pixels.width, self.pixels.height];
        let format = self.pixels.format;
        let target = {
            let mut spares = spares.lock().unwrap();
            spares.size = Some(size);
            spares.float = format == wgpu::TextureFormat::Rgba16Float;
            spares.take()
        }
        .unwrap_or_else(|| OutputTarget::with_format(gpu.device(), size, format));
        let texture = target.view().texture().clone();
        transfer::upload_texture(
            gpu,
            &texture,
            TextureRegion::full(&texture),
            &self.pixels.data,
        )
        .map_err(|e| e.to_string())?;
        let source = self
            .working
            .as_ref()
            .map(|(data, alpha, scale, rect)| {
                let texture = transfer::create_texture_with_data(
                    gpu,
                    &wgpu::TextureDescriptor {
                        label: Some("bae-preview.scope-source"),
                        size: wgpu::Extent3d {
                            width: data.width,
                            height: data.height,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: data.format,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
                        view_formats: &[],
                    },
                    &data.data,
                )?;
                let view = texture.create_view(&Default::default());
                Ok::<_, GpuError>(GpuImage::new(texture, view, *rect, *alpha, *scale))
            })
            .transpose()
            .map_err(|e| e.to_string())?;
        gpu.queue().submit([]);
        let picture = Picture {
            id: registry.create("RAM preview frame"),
            registry: registry.clone(),
            rect: self.rect,
            channels: self.channels.clone(),
            bytes: self.bytes(),
            texture,
            source,
            target: Some(target),
            spares: spares.clone(),
            content_key: 0,
        };
        let slot = self.slot(time, Arc::new(picture));
        registry
            .publish(slot.id, &slot.texture, wgpu::FilterMode::Linear)
            .map_err(|e| e.to_string())?;
        Ok(slot)
    }
}
