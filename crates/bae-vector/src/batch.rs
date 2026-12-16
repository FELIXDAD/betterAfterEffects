//! One frame's vector rasters drawn in one Vello pass ([`VectorBatch`]).
//!
//! Text and shapes are rasterized at their layer's whole transform, as in AE,
//! so a layer that moves or turns is drawn again each frame. Drawn one by one,
//! each such layer ran Vello's whole pipeline and submission (with the CPU
//! waiting for command buffers): 60 moving text layers took 90% of a frame.
//! Batched, the frame's rasters are packed into atlases, each clipped to its
//! own slot, and every atlas is one Vello render; each slot is then copied to
//! a texture of its own (the image a source hands out is never written again:
//! the renderer's pool reuses a texture only once every image of it is gone)
//! and remembered in the source's [`RenderMemo`], where its `render` finds it.

use std::sync::Arc;

use bae_gpu::{GpuContext, wgpu};
use bae_render::{BatchTarget, FrameBatch, IRect, ImageAlpha};
use kurbo::{Affine, Rect};
use vello::peniko;

use crate::render::{RenderMemo, VELLO_FORMAT, VectorBackend, VectorDraw, VelloRenderer};

/// Longest atlas side (texels): well inside every GPU's texture limit and
/// Vello's buffers for one render.
const ATLAS_SIDE: u32 = 4096;
/// Slots start and end on Vello's 16-texel tiles: rasters sharing a tile
/// came out wrong in places (whole tiles of a glyph missing or doubled).
const TILE: u32 = 16;
/// Texels left free after each slot: composites read slots in place, and the
/// filter there must not reach the next one.
const PART_GAP: u32 = 2;

/// A raster a source needs this frame.
struct Job {
    draw: Arc<dyn VectorDraw>,
    memo: Arc<RenderMemo>,
    /// Layer pixels, as for [`VelloRenderer::render_region`].
    roi: IRect,
    scale: f64,
    /// Texels.
    size: [u32; 2],
    /// Sources of this frame that asked for it (equal drawings at the same
    /// sub-texel transform share a memo).
    uses: u32,
}

/// Where a job goes in an atlas.
struct Slot {
    job: usize,
    at: [u32; 2],
}

struct Atlas {
    size: [u32; 2],
    slots: Vec<Slot>,
}

/// The frame's vector rasters (a [`FrameBatch`]).
#[derive(Default)]
pub struct VectorBatch {
    jobs: Vec<Job>,
}

impl VectorBatch {
    /// Draws `roi` (layer pixels) of `draw` at `scale` with the batch, into
    /// `memo` (as [`VelloRenderer::render_region`] would), unless `memo`
    /// already holds it.
    pub fn add(
        &mut self,
        gpu: &Arc<GpuContext>,
        draw: Arc<dyn VectorDraw>,
        memo: &Arc<RenderMemo>,
        roi: IRect,
        scale: f64,
    ) {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let size = [
            (f64::from(roi.width()) * scale).ceil() as u32,
            (f64::from(roi.height()) * scale).ceil() as u32,
        ];
        if size[0] == 0 || size[1] == 0 || memo.has(gpu, roi, scale) {
            return;
        }
        if let Some(job) = self
            .jobs
            .iter_mut()
            .find(|j| Arc::ptr_eq(&j.memo, memo) && j.roi == roi && j.scale == scale)
        {
            job.uses += 1;
            return;
        }
        self.jobs.push(Job {
            draw,
            memo: memo.clone(),
            roi,
            scale,
            size,
            uses: 1,
        });
    }
}

/// Shelf packing: tallest first, left to right, a new atlas when one is full.
/// Jobs larger than an atlas are left to render on their own.
fn pack(jobs: &[Job]) -> Vec<Atlas> {
    let mut order: Vec<usize> = (0..jobs.len())
        .filter(|&i| {
            jobs[i]
                .size
                .iter()
                .all(|&v| v.div_ceil(TILE) * TILE <= ATLAS_SIDE)
        })
        .collect();
    order.sort_by_key(|&i| std::cmp::Reverse(jobs[i].size[1]));
    let mut atlases: Vec<Atlas> = Vec::new();
    let (mut x, mut y, mut shelf) = (0u32, 0u32, 0u32);
    for i in order {
        // At least `PART_GAP` free texels after each slot: composites draw
        // the slots where they are.
        let [w, h] = jobs[i].size.map(|v| (v + PART_GAP).div_ceil(TILE) * TILE);
        if x + w > ATLAS_SIDE {
            (x, y) = (0, y + shelf);
            shelf = 0;
        }
        if atlases.is_empty() || y + h > ATLAS_SIDE {
            atlases.push(Atlas {
                size: [0, 0],
                slots: Vec::new(),
            });
            (x, y, shelf) = (0, 0, 0);
        }
        let atlas = atlases.last_mut().expect("pushed");
        atlas.slots.push(Slot { job: i, at: [x, y] });
        atlas.size = [atlas.size[0].max(x + w), atlas.size[1].max(y + h)];
        x += w;
        shelf = shelf.max(h);
    }
    atlases
}

impl FrameBatch for VectorBatch {
    fn flush(&mut self, target: &mut BatchTarget<'_>) {
        let gpu = &target.gpu().clone();
        let jobs = std::mem::take(&mut self.jobs);
        if jobs.is_empty() {
            return;
        }
        // Whatever is not drawn here renders on its own, as before.
        let Ok(renderer) = VelloRenderer::shared(gpu) else {
            return;
        };
        if renderer.backend() != VectorBackend::Gpu {
            return;
        }
        for atlas in pack(&jobs) {
            let mut scene = vello::Scene::new();
            for slot in &atlas.slots {
                let job = &jobs[slot.job];
                let [x, y] = slot.at.map(f64::from);
                let viewport =
                    Rect::new(x, y, x + f64::from(job.size[0]), y + f64::from(job.size[1]));
                // Glyphs reaching past the region stay out of the next slot.
                scene.push_clip_layer(peniko::Fill::NonZero, Affine::IDENTITY, &viewport);
                let to_texels = Affine::translate((x, y))
                    * Affine::scale(job.scale)
                    * Affine::translate((-f64::from(job.roi.x0), -f64::from(job.roi.y0)));
                job.draw.encode(&mut scene, to_texels, viewport);
                scene.pop_layer();
            }
            // Atlases and rasters come from the renderer's texture pool: the
            // next frame reuses them instead of making new textures.
            let [w, h] = atlas.size;
            let Ok(texture) = target.allocate(VELLO_FORMAT, IRect::from_size(w, h), 1.0, [w, h])
            else {
                continue;
            };
            if renderer
                .render_into(gpu, &scene, &texture.view, w, h)
                .is_err()
            {
                continue;
            }
            let mut encoder =
                gpu.device()
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("bae-vector.batch"),
                    });
            let mut images = Vec::with_capacity(atlas.slots.len());
            for slot in &atlas.slots {
                let job = &jobs[slot.job];
                if !job.memo.drawn_again() {
                    // Drawn for the first time at this transform (a moving
                    // layer is, every frame): the frame's composite draws
                    // its slot of the atlas, no copy and nothing kept.
                    let mut part = texture.part(slot.at, job.roi, 1.0 / job.scale);
                    part.alpha = ImageAlpha::Straight;
                    job.memo.give_once(job.roi, job.scale, part, job.uses);
                    continue;
                }
                let size = wgpu::Extent3d {
                    width: job.size[0],
                    height: job.size[1],
                    depth_or_array_layers: 1,
                };
                let Ok(mut own) = target.allocate(VELLO_FORMAT, job.roi, 1.0 / job.scale, job.size)
                else {
                    continue;
                };
                own.alpha = ImageAlpha::Straight;
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &texture.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: slot.at[0],
                            y: slot.at[1],
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: &own.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    size,
                );
                images.push((slot.job, own));
            }
            gpu.queue().submit([encoder.finish()]);
            for (i, image) in images {
                let job = &jobs[i];
                job.memo.remember(gpu, job.roi, job.scale, &image);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(w: u32, h: u32) -> Job {
        Job {
            draw: Arc::new(crate::scene::VectorScene::default()),
            memo: Arc::default(),
            roi: IRect::from_size(w, h),
            scale: 1.0,
            size: [w, h],
            uses: 1,
        }
    }

    #[test]
    fn slots_do_not_overlap_and_stay_in_their_atlas() {
        let jobs: Vec<Job> = (0..300)
            .map(|i| job(20 + (i * 37) % 600, 10 + (i * 53) % 300))
            .chain([job(5000, 10)])
            .collect();
        let atlases = pack(&jobs);
        let placed: usize = atlases.iter().map(|a| a.slots.len()).sum();
        assert_eq!(placed, 300, "the one wider than an atlas renders alone");
        for atlas in &atlases {
            assert!(atlas.size[0] <= ATLAS_SIDE && atlas.size[1] <= ATLAS_SIDE);
            let rects: Vec<[u32; 4]> = atlas
                .slots
                .iter()
                .map(|s| {
                    let [w, h] = jobs[s.job].size;
                    [s.at[0], s.at[1], s.at[0] + w, s.at[1] + h]
                })
                .collect();
            for (r, s) in rects.iter().zip(&atlas.slots) {
                assert!(r[2] <= atlas.size[0] && r[3] <= atlas.size[1]);
                assert!(s.at[0] % TILE == 0 && s.at[1] % TILE == 0, "on a tile");
            }
            for (i, a) in rects.iter().enumerate() {
                for b in &rects[i + 1..] {
                    let apart = a[2] <= b[0] || b[2] <= a[0] || a[3] <= b[1] || b[3] <= a[1];
                    assert!(apart, "{a:?} {b:?}");
                }
            }
        }
    }
}
