//! Bound the work of area sampling when a textured layer projects to a
//! handful of pixels. One pyramid of sums serves every shutter placement.
use bae_gpu::wgpu::{self, util::DeviceExt};
use glam::DVec2;
use rustc_hash::FxHashMap;

use crate::geom::IRect;
use crate::gpu::{DrawData, SampleData, flags};
use crate::graph::LayerOp;

pub(super) fn needed(d: &DrawData, placements: &[SampleData], bounds: IRect) -> bool {
    let [x, y, right, bottom] = d.rect;
    if d.mode[1] & (flags::DRAFT | flags::WIREFRAME) != 0 || (right - x) * (bottom - y) <= 4096.0 {
        return false;
    }
    // Bound each row of the inverse Jacobian over the draw. For u=X/W,
    // its derivative is (X' W - X W') / W². Both the numerator and W
    // are affine, so their extrema occur at corners. A shutter placement
    // can be tiny even if the union of all placements fills the screen.
    let large = |ix: [f32; 4], iy: [f32; 4], iw: [f32; 4], k: [f32; 2]| {
        if d.mode[1] & flags::PROJECTIVE == 0 {
            return k[0].min(1.0) * k[1].min(1.0) <= 1.0 / 4096.0;
        }
        let mut min_w = f32::INFINITY;
        let mut max_sq = [0.0_f32; 2];
        for x in [bounds.x0 as f32, bounds.x1 as f32] {
            for y in [bounds.y0 as f32, bounds.y1 as f32] {
                let at = |v: [f32; 4]| v[0] * x + v[1] * y + v[2];
                let w = at(iw);
                min_w = min_w.min(w);
                for (axis, row) in [ix, iy].into_iter().enumerate() {
                    let dx = row[0] * w - at(row) * iw[0];
                    let dy = row[1] * w - at(row) * iw[1];
                    max_sq[axis] = max_sq[axis].max(dx * dx + dy * dy);
                }
            }
        }
        let widths = max_sq.map(|v| (v.sqrt() / (min_w * min_w)).max(1.0));
        min_w <= 0.0 || widths[0] * widths[1] >= 4096.0
    };
    if placements.is_empty() {
        large(d.inv_x, d.inv_y, d.inv_w, [d.src[2], d.src[3]])
    } else {
        placements
            .iter()
            .any(|s| large(s.inv_x, s.inv_y, s.inv_w, [s.inv_w[0], s.inv_w[1]]))
    }
}

/// Texels of the base level, which sums 4x4 of the source's. Zeros around them let odd
/// edges survive every halving: the last level is the sum over the complete source.
fn base(texels: u32) -> u32 {
    texels.div_ceil(4).max(1).next_power_of_two()
}

/// Bytes of the pyramid of `texels` of a source.
fn bytes([w, h]: [u32; 2]) -> u64 {
    // Each level has a quarter of the one before.
    u64::from(base(w)) * u64::from(base(h)) * 16 * 4 / 3
}

/// The bytes that drawing layer `op`, whose image has `size` texels of `from` pixels each,
/// takes for a pyramid, if it may need one ([`needed`]): before anything is drawn, and
/// rather too often. `to`: pixels of a texel of the composite.
pub(super) fn expected(op: &LayerOp, size: [u32; 2], from: f64, to: f64) -> Option<u64> {
    use bae_anim::LayerQuality::{Draft, Wireframe};
    let texels = f64::from(size[0]) * f64::from(size[1]);
    if texels <= 4096.0 || matches!(op.quality, Draft | Wireframe) {
        return None;
    }
    let small = match (&op.motion, &op.projection) {
        (None, None) => {
            let area = op.transform.matrix2.determinant().abs();
            area * (from / to).powi(2) <= 1.0 / 2048.0
        }
        (motion, projection) => {
            let c = &op.content;
            let corners = [(c.x0, c.y0), (c.x1, c.y0), (c.x1, c.y1), (c.x0, c.y1)];
            // Its far end can be much smaller than the whole.
            let small = |h: &crate::three_d::Homography| {
                let at = corners.map(|(x, y)| h.map(DVec2::new(x, y)));
                let [Some(a), Some(b), Some(c), Some(d)] = at else {
                    return true;
                };
                let area = (c - a).perp_dot(d - b).abs() / 2.0;
                area / (to * to) <= texels / 256.0
            };
            match motion {
                Some(placements) => placements.iter().any(small),
                None => projection.as_ref().is_some_and(small),
            }
        }
    };
    small.then(|| bytes(size))
}

/// The pyramids of what a composite draws at a time. Layers that show the same picture
/// share one: a thousand small ones of 4K pictures took 22 GB in a frame, and on a Mac more
/// passes than it has room for, which loses the device.
#[derive(Default)]
pub(super) struct Pyramids {
    made: FxHashMap<Source, wgpu::TextureView>,
    /// Level by level.
    work: Vec<(wgpu::BindGroup, [u32; 2])>,
    pub bytes: u64,
}

/// What a pyramid sums: a texture (and the view, where that is not all of it), which part
/// of it, and how its texels are read.
type Source = (wgpu::Texture, Option<wgpu::TextureView>, [u32; 4], [u32; 4]);

impl Pyramids {
    /// That of the texels `rect` of `src`, there after [`Self::draw`].
    pub fn of(
        &mut self,
        device: &wgpu::Device,
        pipe: &wgpu::ComputePipeline,
        src: &crate::GpuImage,
        rect: [f32; 4],
    ) -> wgpu::TextureView {
        let straight = src.alpha == crate::ImageAlpha::Straight;
        let kept = src.kept.map_or([0, 0, 2 * u32::from(straight), 0], |part| {
            let at = [part.x0 - src.rect.x0, part.y0 - src.rect.y0];
            [at[0] as u32, at[1] as u32, 1 + u32::from(straight), 0]
        });
        let rect = rect.map(f32::to_bits);
        // (Each layer has a view of its own of a picture they share.)
        let part = src.texture.depth_or_array_layers() > 1 || src.texture.mip_level_count() > 1;
        let view = part.then(|| src.view.clone());
        let source = (src.texture.clone(), view, rect, kept);
        if let Some(made) = self.made.get(&source) {
            return made.clone();
        }
        let view = self.make(device, pipe, &src.view, [rect, kept]);
        self.made.insert(source, view.clone());
        view
    }

    fn make(
        &mut self,
        device: &wgpu::Device,
        pipe: &wgpu::ComputePipeline,
        src: &wgpu::TextureView,
        params: [[u32; 4]; 2],
    ) -> wgpu::TextureView {
        let [x0, y0, x1, y1] = params[0].map(f32::from_bits);
        let size = [(x0, x1), (y0, y1)].map(|(a, b)| (b.ceil() - a.floor()) as u32);
        let [width, height] = size.map(base);
        self.bytes += bytes(size);
        let levels = width.max(height).ilog2() + 1;
        let pyramid = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bae-render.area"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let layout = pipe.get_bind_group_layout(0);
        let mut input = src.clone();
        for level in 0..levels {
            let view = pyramid.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: level,
                mip_level_count: Some(1),
                ..Default::default()
            });
            let params = match level {
                0 => params,
                _ => [[0; 4]; 2],
            };
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("bae-render.area.rect"),
                contents: bytemuck::bytes_of(&params),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bae-render.area"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&input),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: buffer.as_entire_binding(),
                    },
                ],
            });
            let groups = [width, height].map(|side| (side >> level).max(1).div_ceil(8));
            self.work.push((group, groups));
            input = view;
        }
        pyramid.create_view(&Default::default())
    }

    /// Records all of them, in one pass, and says how many passes that took.
    pub fn draw(&self, encoder: &mut wgpu::CommandEncoder, pipe: &wgpu::ComputePipeline) -> usize {
        if self.work.is_empty() {
            return 0;
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("bae-render.area"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipe);
        for (group, [x, y]) in &self.work {
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(*x, *y, 1);
        }
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pyramid_of_a_4k_picture() {
        assert_eq!(bytes([3840, 2160]), 1024 * 1024 * 16 * 4 / 3);
        assert_eq!(bytes([1, 1]), 21);
    }
}
