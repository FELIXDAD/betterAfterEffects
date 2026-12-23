//! The open compute pass ([`EffectTarget::compute_pass`]) ends before the
//! encoder records anything else: dispatches, a copy and a render pass in one
//! submission come out exactly as when each step is submitted on its own.

use bae_gpu::wgpu;
use bae_render::{GpuImage, IRect, ImageAlpha};

use crate::target::{EffectTarget, Standalone};

/// Dispatches, then a copy and a render pass through the encoder, then
/// dispatches reading what they wrote; `split` submits after every step.
fn steps(target: &mut Standalone, input: &GpuImage, split: bool) -> Vec<[u32; 4]> {
    let mut straight = input.clone();
    straight.alpha = ImageAlpha::Straight;
    // A dispatch into the open compute pass.
    let a = crate::common::premultiplied(target, &straight).unwrap();
    if split {
        target.flush();
    }
    // A copy through the encoder (it ends the pass).
    let b = target.allocate(a.rect, a.pixel_scale).unwrap();
    let [w, h] = a.texel_size();
    target.encoder().copy_texture_to_texture(
        a.texture.as_image_copy(),
        b.texture.as_image_copy(),
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    if split {
        target.flush();
    }
    // A render pass through the encoder.
    let c = target.allocate(a.rect, a.pixel_scale).unwrap();
    {
        let _pass = target
            .encoder()
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test.clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &c.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.25,
                            g: 0.5,
                            b: 0.75,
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
    }
    if split {
        target.flush();
    }
    // Dispatches reading what the copy and the render pass wrote.
    let mut cleared = c.clone();
    cleared.alpha = ImageAlpha::Straight;
    let d = crate::common::premultiplied(target, &cleared).unwrap();
    let e = crate::common::blurred(target, &b, 6.0).unwrap();
    target.finish().unwrap();
    let gpu = target.gpu().clone();
    [d, e]
        .iter()
        .flat_map(|image| bae_render::testing::read_pixels(&gpu, image).unwrap())
        .map(|p| p.map(f32::to_bits))
        .collect()
}

#[test]
fn work_recorded_after_dispatches_follows_them() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let rect = IRect::from_size(48, 32);
    let pixels: Vec<[f32; 4]> = (0..48 * 32)
        .map(|i| {
            let (x, y) = ((i % 48) as f32 / 48.0, (i / 48) as f32 / 32.0);
            [x, y, 1.0 - x, 0.25 + 0.75 * y]
        })
        .collect();
    let input = bae_render::testing::upload(&gpu, rect, 1.0, &pixels).unwrap();
    let format = wgpu::TextureFormat::Rgba16Float;
    let together = steps(&mut Standalone::new(gpu.clone(), format), &input, false);
    let apart = steps(&mut Standalone::new(gpu.clone(), format), &input, true);
    assert!(together.iter().any(|p| p[3] != 0), "something written");
    assert!(
        together == apart,
        "one submission differs from separate ones"
    );
}
