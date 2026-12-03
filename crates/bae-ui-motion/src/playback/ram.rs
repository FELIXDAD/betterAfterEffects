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
    working: Option<(ImageData, ImageAlpha, f64)>,
}

/// The render worker needs at most one staging buffer. Return it to the
/// shared GPU budget after mapping so later frames can reuse it.
#[derive(Default)]
pub(super) struct Readback(Option<(wgpu::Buffer, bae_render::cache::RetainedGpuBytes)>);

impl Readback {
    fn read(&mut self, gpu: &GpuContext, texture: &wgpu::Texture) -> Result<ImageData, GpuError> {
        let mut encoder = gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("bae-preview.readback"),
            });
        let buffer = self.0.take().map(|(buffer, _)| buffer);
        let copy = transfer::TextureReadback::record_reusing(
            gpu,
            &mut encoder,
            texture,
            TextureRegion::full(texture),
            buffer,
        )?;
        gpu.queue().submit([encoder.finish()]);
        let mapped = copy.map().wait_mapped(gpu)?;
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
        let buffer = mapped.into_buffer();
        if let Some(charge) = bae_render::cache::RetainedGpuBytes::claim(buffer.size()) {
            self.0 = Some((buffer, charge));
        }
        Ok(ImageData {
            width,
            height,
            format,
            bytes_per_row,
            data,
        })
    }
}

impl RamFrame {
    pub(super) fn capture(
        gpu: &GpuContext,
        slot: &Slot,
        readback: &mut Readback,
    ) -> Result<Self, GpuError> {
        let working = slot
            .source
            .as_ref()
            .map(|source| {
                readback
                    .read(gpu, &source.texture)
                    .map(|data| (data, source.alpha, source.pixel_scale))
            })
            .transpose()?;
        Ok(Self {
            pixels: Arc::new(readback.read(gpu, &slot.texture)?),
            rect: slot.rect,
            errors: slot.errors.clone(),
            channels: slot.channels.clone(),
            working,
        })
    }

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
            .map(|(data, alpha, scale)| {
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
                Ok::<_, GpuError>(GpuImage::new(texture, view, self.rect, *alpha, *scale))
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
