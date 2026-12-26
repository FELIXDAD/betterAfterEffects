//! Bound the work of area sampling when a textured layer projects to a
//! handful of pixels. One pyramid of sums serves every shutter placement.
use bae_gpu::wgpu::{self, util::DeviceExt};

use crate::geom::IRect;
use crate::gpu::{DrawData, SampleData, flags};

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

pub(super) fn reduce(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    pipe: &wgpu::ComputePipeline,
    src: &crate::GpuImage,
    rect: [f32; 4],
) -> (wgpu::TextureView, usize) {
    // The base sums 4x4 texels. Pad with zeros so odd edges survive every
    // halving and the last level is the sum over the complete source.
    let extent = |a: f32, b: f32| {
        ((b.ceil() - a.floor()) as u32)
            .div_ceil(4)
            .next_power_of_two()
    };
    let (width, height) = (extent(rect[0], rect[2]), extent(rect[1], rect[3]));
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
    let straight = src.alpha == crate::ImageAlpha::Straight;
    let kept = src.kept.map_or([0, 0, 2 * u32::from(straight), 0], |part| {
        let at = [part.x0 - src.rect.x0, part.y0 - src.rect.y0];
        [at[0] as u32, at[1] as u32, 1 + u32::from(straight), 0]
    });
    let mut input = src.view.clone();
    for level in 0..levels {
        let view = pyramid.create_view(&wgpu::TextureViewDescriptor {
            base_mip_level: level,
            mip_level_count: Some(1),
            ..Default::default()
        });
        let params = match level {
            0 => [rect.map(f32::to_bits), kept],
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
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("bae-render.area"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(
            (width >> level).max(1).div_ceil(8),
            (height >> level).max(1).div_ceil(8),
            1,
        );
        input = view;
    }
    (pyramid.create_view(&Default::default()), levels as usize)
}
