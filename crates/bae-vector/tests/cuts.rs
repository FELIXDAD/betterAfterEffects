//! Clips, masks and pictures in a drawing, on the GPU and on the CPU backend.

use std::sync::Arc;

use bae_gpu::wgpu;
use bae_render::{IRect, testing};
use bae_vector::render::{VectorBackend, VelloRenderer};
use bae_vector::{
    BlendMode, Brush, ClipDraw, DrawItem, FillDraw, FillRule, ImageDraw, LayerDraw, MaskBy,
    MaskDraw, Picture, VectorScene,
};
use kurbo::{Affine, Rect, Shape as _};

fn rect(r: Rect, color: [f32; 4]) -> DrawItem {
    DrawItem::Fill(FillDraw {
        path: r.to_path(0.1),
        transform: Affine::IDENTITY,
        rule: FillRule::NonZero,
        brush: Brush::Solid(color),
        opacity: 1.0,
    })
}

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const WHITE: [f32; 4] = [1.0; 4];

fn all() -> Rect {
    Rect::new(0.0, 0.0, 40.0, 40.0)
}

/// `items` over 40 × 40 pixels, premultiplied, on each backend there is here.
fn drawn(items: Vec<DrawItem>, look: impl Fn(&str, &dyn Fn(u32, u32) -> [i32; 4])) {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let scene = VectorScene { items };
    let mut backends = vec![VectorBackend::Cpu];
    // Vello's compute pipelines crash WARP.
    if gpu.adapter_info().device_type != wgpu::DeviceType::Cpu {
        backends.push(VectorBackend::Gpu);
    }
    for backend in backends {
        let renderer = VelloRenderer::with_backend(&gpu, backend).unwrap();
        let roi = IRect::from_size(40, 40);
        let image = renderer.render_region(&gpu, roi, 1.0, &scene).unwrap();
        let texels = testing::read_pixels(&gpu, &image).unwrap();
        let at = |x: u32, y: u32| {
            let [r, g, b, a] = texels[(y * 40 + x) as usize];
            // Vello writes straight alpha, vello_cpu premultiplied.
            let k = if backend == VectorBackend::Gpu {
                a
            } else {
                1.0
            };
            [r * k, g * k, b * k, a].map(|v| (v * 255.0).round() as i32)
        };
        look(&format!("{backend:?}"), &at);
    }
}

#[track_caller]
fn near(on: &str, a: [i32; 4], b: [i32; 4]) {
    let off = a.iter().zip(b).map(|(a, b)| (a - b).abs()).max();
    assert!(off <= Some(2), "{on}: {a:?} is not {b:?}");
}

#[test]
fn a_layer_shows_where_its_clip_is() {
    let mut path = Rect::new(5.0, 5.0, 35.0, 35.0).to_path(0.1);
    path.extend(Rect::new(15.0, 15.0, 25.0, 25.0).to_path(0.1));
    let mut inner = LayerDraw::new(0.5, BlendMode::Normal, vec![rect(all(), RED)]);
    inner.clip = Some(Box::new(ClipDraw {
        path,
        transform: Affine::IDENTITY,
        rule: FillRule::EvenOdd,
    }));
    let mut outer = LayerDraw::new(1.0, BlendMode::Normal, vec![DrawItem::Layer(inner)]);
    outer.clip = Some(Box::new(ClipDraw {
        path: Rect::new(0.0, 0.0, 10.0, 20.0).to_path(0.1),
        transform: Affine::scale(2.0),
        rule: FillRule::NonZero,
    }));
    let items = vec![DrawItem::Layer(outer)];
    let bounds = VectorScene {
        items: items.clone(),
    }
    .bounds(true)
    .unwrap();
    assert_eq!(bounds, Rect::new(5.0, 5.0, 20.0, 35.0));
    drawn(items, |on, at| {
        near(on, at(8, 8), [128, 0, 0, 128]);
        for (x, y) in [(2, 2), (18, 18), (30, 8)] {
            near(on, at(x, y), [0; 4]);
        }
    });
}

/// Three colors that meet between two pixels, with nothing below.
#[test]
fn what_lies_side_by_side_leaves_no_line_between() {
    let (x, y) = (20.25, 20.5);
    let faces = vec![
        rect(Rect::new(4.0, 4.0, x, 36.0), RED),
        rect(Rect::new(x, 4.0, 36.0, y), [0.0, 1.0, 0.0, 1.0]),
        rect(Rect::new(x, y, 36.0, 35.5), [0.0, 0.0, 1.0, 1.0]),
    ];
    let mut layer = LayerDraw::new(1.0, BlendMode::Normal, faces);
    layer.side_by_side = true;
    drawn(vec![DrawItem::Layer(layer)], |on, at| {
        near(on, at(20, 10), [64, 191, 0, 255]);
        near(on, at(30, 20), [0, 128, 128, 255]);
        near(on, at(20, 20), [64, 96, 96, 255]);
        // Outside it is as smooth as before.
        near(on, at(30, 35), [0, 0, 128, 128]);
        near(on, at(30, 36), [0; 4]);
    });
}

#[test]
fn a_layer_shows_as_much_as_its_mask_says() {
    let left = Rect::new(0.0, 0.0, 20.0, 40.0);
    let half = vec![rect(left, [0.5, 0.5, 0.5, 1.0])];
    let green = vec![rect(left, [0.0, 1.0, 0.0, 0.5])];
    let by_alpha = |inverted| MaskDraw {
        items: green.clone(),
        by: MaskBy::Alpha,
        inverted,
    };
    let of = |v: f64| (v * 255.0).round() as i32;
    // The mask, and how much shows where it is drawn and where it is not.
    for (mask, here, there) in [
        (MaskDraw::light(half.clone(), false), of(0.5), 0),
        (MaskDraw::light(half, true), of(0.5), 255),
        (MaskDraw::light(green.clone(), false), of(0.59 * 0.5), 0),
        (by_alpha(false), of(0.5), 0),
        (by_alpha(true), of(0.5), 255),
    ] {
        let said = format!("{:?} {}", mask.by, mask.inverted);
        let mut layer = LayerDraw::new(1.0, BlendMode::Normal, vec![rect(all(), WHITE)]);
        layer.mask = Some(Box::new(mask));
        drawn(vec![rect(all(), RED), DrawItem::Layer(layer)], |on, at| {
            let on = format!("{on} {said}");
            near(&on, at(10, 10), [255, here, here, 255]);
            near(&on, at(30, 30), [255, there, there, 255]);
        });
    }
}

#[test]
fn a_picture_is_drawn_large_and_small() {
    // Black and white pixels in turn, the right half clear.
    let pixel = |i: usize| match (i % 16 < 8, (i / 16 + i) % 2) {
        (true, 0) => [255; 4],
        (true, _) => [0, 0, 0, 255],
        _ => [9, 9, 9, 0],
    };
    let pixels: Vec<u8> = (0..256).flat_map(pixel).collect();
    let picture = Arc::new(Picture::new([16, 16], pixels, false).unwrap());
    let image = |transform, opacity| {
        DrawItem::Image(ImageDraw {
            picture: picture.clone(),
            transform,
            opacity,
        })
    };
    // Four pixels for each: squares.
    drawn(vec![image(Affine::scale(4.0), 0.5)], |on, at| {
        near(on, at(1, 1), [128, 128, 128, 128]);
        near(on, at(6, 1), [0, 0, 0, 128]);
        near(on, at(1, 7), [0, 0, 0, 128]);
        near(on, at(33, 1), [0; 4]);
    });
    // A quarter of one: all of them have a part in it.
    drawn(vec![image(Affine::scale(0.25), 1.0)], |on, at| {
        near(on, at(0, 1), [128, 128, 128, 255]);
        near(on, at(3, 1), [0; 4]);
        near(on, at(5, 1), [0; 4]);
    });
}
