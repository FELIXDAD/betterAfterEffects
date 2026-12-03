//! Display-ready preview frames in system memory. Transfers run on playback
//! workers. The timeline and the UI thread only look up keys and show textures.

use super::{Slot, Spares};
use bae_gpu::transfer::{self, ImageData, TextureRegion};
use bae_gpu::{GpuContext, GpuError, viewport::ViewportTextureRegistry, wgpu};
use bae_render::{GpuImage, IRect, ImageAlpha, OutputTarget};
use std::sync::{Arc, Mutex};

pub(super) struct RamFrame {
    pub(super) pixels: Arc<ImageData>,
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

    pub(super) fn finish(
        self,
        gpu: &GpuContext,
        slot: &Slot,
    ) -> Result<(RamFrame, Buffers), GpuError> {
        let mut buffers = Buffers::default();
        let mut wait = std::time::Duration::ZERO;
        let mut pack = std::time::Duration::ZERO;
        let mut finish = |pending: transfer::PendingReadback,
                          texture: &wgpu::Texture,
                          spare: &mut Option<Buffer>| {
            let start = std::time::Instant::now();
            let mapped = pending.wait_mapped(gpu)?;
            let mapped_at = std::time::Instant::now();
            wait += mapped_at - start;
            let (width, height, format) = (texture.width(), texture.height(), texture.format());
            let bytes_per_row =
                width * transfer::bytes_per_pixel(format).expect("validated by readback");
            let data = mapped.with_rows(|rows, stride| {
                let len = bytes_per_row as usize;
                if stride == len {
                    return rows[..len * height as usize].to_vec();
                }
                let mut data = Vec::with_capacity(len * height as usize);
                for row in rows.chunks_exact(stride).take(height as usize) {
                    data.extend_from_slice(&row[..len]);
                }
                data
            })?;
            pack += mapped_at.elapsed();
            let buffer = mapped.into_buffer();
            *spare = bae_render::cache::RetainedGpuBytes::claim(buffer.size())
                .map(|charge| (buffer, charge));
            Ok::<_, GpuError>(ImageData {
                width,
                height,
                format,
                bytes_per_row,
                data,
            })
        };
        let pixels = Arc::new(finish(self.display, &slot.texture, &mut buffers.display)?);
        let working = self
            .working
            .zip(slot.source.as_ref())
            .map(|(copy, s)| {
                finish(copy, &s.texture, &mut buffers.working)
                    .map(|data| (data, s.alpha, s.pixel_scale, s.rect))
            })
            .transpose()?;
        tracing::debug!(target: "bae_graph_timing", frame_time = slot.time.0, map_wait_us = wait.as_micros() as u64, pack_us = pack.as_micros() as u64, "RAM preview transfer");
        Ok((
            RamFrame {
                pixels,
                rect: slot.rect,
                errors: slot.errors.clone(),
                channels: slot.channels.clone(),
                working,
            },
            buffers,
        ))
    }
}

impl RamFrame {
    /// A disk hit already has tightly packed display pixels in RAM.
    pub(super) fn from_disk(slot: &Slot, data: Vec<u8>) -> Self {
        let width = slot.texture.width();
        Self {
            pixels: Arc::new(ImageData {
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

    pub(super) fn upload(
        &self,
        gpu: &GpuContext,
        registry: &Arc<ViewportTextureRegistry>,
        spares: &Arc<Mutex<Spares>>,
        time: bae_model::Time,
    ) -> Result<Arc<Slot>, String> {
        let size = [self.pixels.width, self.pixels.height];
        let target = {
            let mut spares = spares.lock().unwrap();
            spares.size = Some(size);
            spares.take()
        }
        .unwrap_or_else(|| OutputTarget::new(gpu.device(), size));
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
        let slot = Arc::new(Slot {
            id: registry.create("RAM preview frame"),
            registry: registry.clone(),
            rect: self.rect,
            time,
            errors: self.errors.clone(),
            channels: self.channels.clone(),
            bytes: self.bytes(),
            texture,
            source,
            target: Some(target),
            spares: spares.clone(),
        });
        registry
            .publish(slot.id, &slot.texture, wgpu::FilterMode::Linear)
            .map_err(|e| e.to_string())?;
        Ok(slot)
    }
}
