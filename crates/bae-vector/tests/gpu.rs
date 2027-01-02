//! Shape rendering on the GPU through Vello. Tests skip (pass with a note) when
//! the machine has no usable adapter; `BAE_REQUIRE_GPU=1` makes that a failure.

use std::sync::Arc;

use bae_gpu::GpuContext;
use bae_model::Time;
use bae_render::{IRect, LayerSource, SourceRequest, testing};
use bae_vector::render::{ShapeSource, VelloRenderer};
use bae_vector::{
    BlendMode, Brush, Composite, Direction, EllipseShape, FillRule, Gradient, GradientKind,
    GradientStop, GroupTransform, Operator, Paint, PaintKind, PathItem, PathSource, RectShape,
    ShapeGroup, ShapeItem, StrokeStyle, TrimPaths, VectorScene,
};
use kurbo::Point;

fn gpu() -> Option<Arc<GpuContext>> {
    let ctx = bae_gpu::testing::shared_context()?;
    // Vello's compute pipelines crash the process (STATUS_ACCESS_VIOLATION) on WARP,
    // the software D3D12 adapter of GPU-less Windows CI runners: skip software
    // adapters like the no-GPU case (see tests/evaluated.rs).
    if ctx.adapter_info().device_type == vello::wgpu::DeviceType::Cpu {
        eprintln!(
            "skipping Vello GPU test on software adapter {:?}",
            ctx.adapter_info().name
        );
        return None;
    }
    Some(ctx)
}

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

fn rect(w: f64, h: f64, x: f64, y: f64) -> ShapeItem {
    ShapeItem::Path(PathItem {
        source: PathSource::Rect(RectShape {
            size: [w, h],
            position: [x, y],
            roundness: 0.0,
        }),
        direction: Direction::Normal,
    })
}

fn fill(color: [f32; 4]) -> ShapeItem {
    ShapeItem::Paint(Paint {
        kind: PaintKind::Fill(FillRule::NonZero),
        brush: Brush::Solid(color),
        opacity: 1.0,
        blend: BlendMode::Normal,
        composite: Composite::Below,
    })
}

/// Texels of a source rendered through `LayerSource::render` (bae-render's
/// testing entry): straight RGBA8 values of `roi ∩ bounds`, row major.
struct Image {
    texels: Vec<[f32; 4]>,
    /// Covered layer pixels.
    rect: IRect,
    /// Texels per row and rows.
    size: [u32; 2],
}

impl Image {
    fn texel(&self, x: u32, y: u32) -> [u8; 4] {
        let p = self.texels[(y * self.size[0] + x) as usize];
        p.map(|v| (v * 255.0).round() as u8)
    }
}

fn render_source(gpu: &Arc<GpuContext>, source: &ShapeSource, roi: IRect, scale: f64) -> Image {
    let request = SourceRequest {
        roi,
        scale,
        time: Time::ZERO,
    };
    let image = testing::render_source(gpu, source, &request).expect("render");
    Image {
        texels: testing::read_pixels(gpu, &image).expect("readback"),
        rect: roi.intersect(&source.bounds()),
        size: image.texel_size(),
    }
}

/// Renders `root` over `roi` and returns the pixels with the covered rect.
fn render(gpu: &Arc<GpuContext>, root: &ShapeGroup, roi: IRect, scale: f64) -> (Image, IRect) {
    let source = ShapeSource::new(Arc::new(VectorScene::from_group(root)));
    let image = render_source(gpu, &source, roi, scale);
    let rect = image.rect;
    (image, rect)
}

/// RGBA8 of layer pixel (x, y) in an image covering `rect` at scale 1.
fn at(img: &Image, rect: IRect, x: i32, y: i32) -> [u8; 4] {
    img.texel((x - rect.x0) as u32, (y - rect.y0) as u32)
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn identical_drawings_share_a_texture_and_keep_each_layers_scale() {
    use bae_render::{CustomContent, SourceProvider};
    use bae_vector::render::ShapeProvider;
    let Some(gpu) = gpu() else { return };
    let provider = ShapeProvider::new();
    let source = |index: u64, color| {
        let root = ShapeGroup::new()
            .with(rect(40.0, 20.0, 0.0, 0.0))
            .with(fill(color));
        provider
            .source(&CustomContent {
                provider: bae_vector::SHAPE_PROVIDER.into(),
                prim: bae_model::PrimPath::new(&format!("/shape_{index}")).unwrap(),
                size: None,
                hash: index,
                data: Arc::new(VectorScene::from_group(&root)),
            })
            .unwrap()
    };
    let raster = |s: &dyn LayerSource, scale| {
        testing::render_source(
            &gpu,
            s,
            &SourceRequest {
                roi: s.bounds(),
                scale,
                time: Time::ZERO,
            },
        )
        .unwrap()
        .texture
    };
    let a = source(1, RED);
    let b = source(2, RED);
    let c = source(3, BLUE);
    let first = raster(&*a, 1.0);
    assert_eq!(raster(&*b, 1.0), first);
    assert_ne!(raster(&*b, 0.5), first);
    assert_eq!(raster(&*a, 1.0), first);
    assert_ne!(raster(&*c, 1.0), first);
}

#[test]
fn filled_rectangle_around_the_layer_origin() {
    let Some(gpu) = gpu() else { return };
    let root = ShapeGroup::new()
        .with(rect(40.0, 20.0, 0.0, 0.0))
        .with(fill(RED));
    let source = ShapeSource::new(Arc::new(VectorScene::from_group(&root)));
    // Shapes are drawn around the layer origin: bounds start at negative pixels.
    assert_eq!(source.bounds(), IRect::new(-21, -11, 21, 11));
    assert_eq!(source.size(), [21, 11]);
    let (img, r) = render(&gpu, &root, source.bounds(), 1.0);
    assert_eq!(img.size, [42, 22]);
    assert_eq!(at(&img, r, 0, 0), [255, 0, 0, 255]);
    assert_eq!(at(&img, r, -20, -10), [255, 0, 0, 255]);
    assert_eq!(at(&img, r, 19, 9), [255, 0, 0, 255]);
    assert_eq!(at(&img, r, 20, 0)[3], 0, "outside the right edge");
    assert_eq!(at(&img, r, 0, -11)[3], 0, "outside the top edge");
}

#[test]
fn half_resolution_and_partial_roi() {
    let Some(gpu) = gpu() else { return };
    let root = ShapeGroup::new()
        .with(rect(40.0, 40.0, 0.0, 0.0))
        .with(fill(BLUE));
    let source = ShapeSource::new(Arc::new(VectorScene::from_group(&root)));
    let img = render_source(&gpu, &source, IRect::new(0, 0, 40, 40), 0.5);
    // Clipped to the content bounds, half resolution: 21 px → 11 texels.
    assert_eq!(img.rect, IRect::new(0, 0, 21, 21));
    assert_eq!(img.size, [11, 11]);
    assert_eq!(img.texel(0, 0), [0, 0, 255, 255]);
    assert_eq!(img.texel(9, 9), [0, 0, 255, 255]);
    assert_eq!(img.texel(10, 10)[3], 0);
}

#[test]
fn trimmed_stroke_draws_only_the_kept_part() {
    let Some(gpu) = gpu() else { return };
    let root = ShapeGroup::new()
        .with(ShapeItem::Path(PathItem {
            source: PathSource::Ellipse(EllipseShape {
                size: [100.0, 100.0],
                position: [0.0, 0.0],
            }),
            direction: Direction::Normal,
        }))
        .with(ShapeItem::Paint(Paint {
            kind: PaintKind::Stroke(StrokeStyle {
                width: 10.0,
                ..StrokeStyle::default()
            }),
            brush: Brush::Solid(RED),
            opacity: 1.0,
            blend: BlendMode::Normal,
            composite: Composite::Below,
        }))
        .with(ShapeItem::Operator(Operator::Trim(TrimPaths {
            end: 50.0,
            ..TrimPaths::default()
        })));
    let roi = IRect::new(-60, -60, 60, 60);
    let (img, r) = render(&gpu, &root, roi, 1.0);
    // From 12 o'clock clockwise to 6 o'clock: the right half only. The left
    // half is not even inside the content bounds.
    assert!(r.x0 > -30, "{r:?}");
    assert_eq!(at(&img, r, 50, 0), [255, 0, 0, 255]);
    assert_eq!(at(&img, r, 2, -50), [255, 0, 0, 255]);
    assert_eq!(at(&img, r, -3, -50)[3], 0, "butt cap at 12 o'clock");
    assert_eq!(at(&img, r, 0, 0)[3], 0, "stroke, not fill");
}

#[test]
fn even_odd_fill_leaves_a_hole() {
    let Some(gpu) = gpu() else { return };
    let root = ShapeGroup::new()
        .with(rect(60.0, 60.0, 0.0, 0.0))
        .with(rect(20.0, 20.0, 0.0, 0.0))
        .with(ShapeItem::Paint(Paint {
            kind: PaintKind::Fill(FillRule::EvenOdd),
            brush: Brush::Solid(RED),
            opacity: 1.0,
            blend: BlendMode::Normal,
            composite: Composite::Below,
        }));
    let (img, r) = render(&gpu, &root, IRect::new(-31, -31, 31, 31), 1.0);
    assert_eq!(at(&img, r, 0, 0)[3], 0);
    assert_eq!(at(&img, r, 20, 0), [255, 0, 0, 255]);
    // Non-zero with both rectangles clockwise fills the hole.
    let mut nonzero = root.clone();
    if let ShapeItem::Paint(p) = &mut nonzero.items[2] {
        p.kind = PaintKind::Fill(FillRule::NonZero);
    }
    let (img, r) = render(&gpu, &nonzero, IRect::new(-31, -31, 31, 31), 1.0);
    assert_eq!(at(&img, r, 0, 0), [255, 0, 0, 255]);
}

#[test]
fn group_opacity_is_isolated() {
    let Some(gpu) = gpu() else { return };
    // Two overlapping opaque fills in a 50 % group: the overlap stays at 50 %.
    let group = ShapeGroup {
        transform: GroupTransform {
            opacity: 50.0,
            ..GroupTransform::default()
        },
        ..ShapeGroup::new()
    }
    .with(rect(20.0, 20.0, -5.0, 0.0))
    .with(fill(RED))
    .with(rect(20.0, 20.0, 5.0, 0.0))
    .with(fill(BLUE));
    let root = ShapeGroup::new().with(ShapeItem::Group(group));
    let (img, r) = render(&gpu, &root, IRect::new(-20, -20, 20, 20), 1.0);
    let overlap = at(&img, r, 0, 0);
    let single = at(&img, r, 12, 0);
    assert!((i32::from(overlap[3]) - 128).abs() <= 1, "{overlap:?}");
    assert!((i32::from(single[3]) - 128).abs() <= 1, "{single:?}");
    // Red is drawn last (top of the list), so the overlap is red.
    assert_eq!(&overlap[..3], &[255, 0, 0]);
}

#[test]
fn linear_gradient_in_group_space() {
    let Some(gpu) = gpu() else { return };
    let root = ShapeGroup::new()
        .with(rect(100.0, 10.0, 50.0, 0.0))
        .with(ShapeItem::Paint(Paint {
            kind: PaintKind::Fill(FillRule::NonZero),
            brush: Brush::Gradient(Gradient {
                kind: GradientKind::Linear,
                start: Point::new(0.0, 0.0),
                end: Point::new(100.0, 0.0),
                transform: kurbo::Affine::IDENTITY,
                stops: vec![
                    GradientStop {
                        offset: 0.0,
                        color: RED,
                    },
                    GradientStop {
                        offset: 1.0,
                        color: BLUE,
                    },
                ],
            }),
            opacity: 1.0,
            blend: BlendMode::Normal,
            composite: Composite::Below,
        }));
    let (img, r) = render(&gpu, &root, IRect::new(0, -5, 100, 5), 1.0);
    let left = at(&img, r, 0, 0);
    let mid = at(&img, r, 50, 0);
    let right = at(&img, r, 99, 0);
    assert!(left[0] > 250 && left[2] < 5, "{left:?}");
    assert!(right[2] > 250 && right[0] < 5, "{right:?}");
    assert!((i32::from(mid[0]) - 127).abs() <= 3, "{mid:?}");
    assert!((i32::from(mid[2]) - 127).abs() <= 3, "{mid:?}");
}

#[test]
fn shared_renderer_is_reused() {
    let Some(gpu) = gpu() else { return };
    let a = VelloRenderer::shared(&gpu).unwrap();
    let kept = Arc::downgrade(&a);
    drop(a);
    // Kept for the context's lifetime, not just while someone holds it.
    let b = VelloRenderer::shared(&gpu).unwrap();
    assert!(std::ptr::eq(kept.as_ptr(), Arc::as_ptr(&b)));
}

/// A vertical edge covers its column by exactly the part of the pixel it
/// leaves: Vello divided two nearly equal numbers by 1e-6 there, off by up to
/// a quarter depending on how the float operations were ordered
/// (vendor/vello_shaders/BAE-PATCH.md).
#[test]
fn vertical_edges_cover_their_pixel_exactly() {
    let Some(gpu) = gpu() else { return };
    for step in 1..20 {
        let offset = f64::from(step) / 20.0;
        // Edges at offset − 10 and offset + 10.
        let root = ShapeGroup::new()
            .with(rect(20.0, 8.0, offset, 0.0))
            .with(fill(RED));
        let (img, r) = render(&gpu, &root, IRect::new(-16, -8, 16, 8), 1.0);
        let left = at(&img, r, -10, 0)[3];
        let right = at(&img, r, 10, 0)[3];
        let want = |covered: f64| (covered * 255.0).round() as i32;
        assert!(
            (i32::from(left) - want(1.0 - offset)).abs() <= 1,
            "offset {offset}: left {left}"
        );
        assert!(
            (i32::from(right) - want(offset)).abs() <= 1,
            "offset {offset}: right {right}"
        );
    }
}

/// The same drawing comes out the same every time: a tile's segments arrive
/// in an order set by atomics, so Vello's coverage is summed in fixed point.
#[test]
fn renders_are_deterministic() {
    let Some(gpu) = gpu() else { return };
    let mut root = ShapeGroup::new();
    for i in 0..40 {
        let t = f64::from(i);
        root = root
            .with(ShapeItem::Path(PathItem {
                source: PathSource::Ellipse(EllipseShape {
                    size: [30.0 + t * 1.7, 18.0 + t * 0.9],
                    position: [(t * 7.3) % 60.0 - 30.0, (t * 4.1) % 40.0 - 20.0],
                }),
                direction: Direction::Normal,
            }))
            .with(fill([0.9, 0.5 + 0.01 * t as f32, 0.2, 0.6]));
    }
    let first = render(&gpu, &root, IRect::new(-48, -32, 48, 32), 1.37).0;
    for _ in 0..6 {
        let again = render(&gpu, &root, IRect::new(-48, -32, 48, 32), 1.37).0;
        assert!(first.texels == again.texels, "a render differs");
    }
}

fn ellipse(w: f64, h: f64) -> ShapeItem {
    ShapeItem::Path(PathItem {
        source: PathSource::Ellipse(EllipseShape {
            size: [w, h],
            position: [0.0, 0.0],
        }),
        direction: Direction::Normal,
    })
}

/// Curves are flattened finely enough that a filled circle keeps its area:
/// with Vello's 0.25 px tolerance a 40 px circle covered 1236 px² instead of
/// 1257 (After Effects: 1260), its edge 0.17 px inside.
#[test]
fn circles_keep_their_area() {
    let Some(gpu) = gpu() else { return };
    let root = ShapeGroup::new().with(ellipse(40.0, 40.0)).with(fill(RED));
    let (img, _) = render(&gpu, &root, IRect::new(-24, -24, 24, 24), 1.0);
    let area: f64 = img.texels.iter().map(|p| f64::from(p[3])).sum();
    // The Bézier circle (kappa 4(√2−1)/3) covers 1257.0 px².
    assert!((area - 1257.0).abs() < 3.0, "area {area}");
}

/// A placed shape is drawn at its composition transform: an edge at a
/// fractional position covers exactly its share of the pixel (a layer-space
/// raster moved by a quarter pixel spread it over two pixels), a move by
/// whole pixels reuses the raster, and a fractional move draws it again.
#[test]
fn placed_shapes_keep_sharp_edges_and_reuse_whole_pixel_moves() {
    let Some(gpu) = gpu() else { return };
    let source = ShapeSource::new(Arc::new(VectorScene::from_group(
        &ShapeGroup::new()
            .with(rect(20.0, 8.0, 0.0, 0.0))
            .with(fill(RED)),
    )));
    let render = |origin: i32, phase: f64| {
        let bounds = IRect::new(origin - 12, -6, origin + 12, 6);
        let placed = source
            .placed([1., 0., 0., 1., f64::from(origin) + phase, 0.], bounds)
            .unwrap();
        let request = SourceRequest {
            roi: bounds,
            scale: 1.0,
            time: Time::ZERO,
        };
        let image = testing::render_source(&gpu, placed.as_ref(), &request).unwrap();
        let texels = testing::read_pixels(&gpu, &image).unwrap();
        (image, texels)
    };
    let (first, texels) = render(0, 0.25);
    // Edges at -9.75 and 10.25: pixel -10 is 25 % covered, -9 fully, 10 25 %.
    let alpha = |x: i32| (texels[(x + 12) as usize + 24 * 6][3] * 255.0).round() as i32;
    assert!((alpha(-10) - 191).abs() <= 1, "{}", alpha(-10));
    assert_eq!(alpha(-9), 255);
    assert!((alpha(10) - 64).abs() <= 1, "{}", alpha(10));
    assert_eq!(alpha(11), 0);
    let (moved, _) = render(3, 0.25);
    assert_eq!(first.texture, moved.texture);
    assert_eq!(moved.rect.x0, -9);
    let (subpixel, _) = render(3, 0.75);
    assert_ne!(moved.texture, subpixel.texture);
}

/// A group's blend mode applies to the groups below it in the layer (AE
/// 26.2.1, 8 bpc: a blue rectangle over an orange one, sampled where they
/// overlap).
#[test]
fn group_blend_modes_match_ae() {
    let Some(gpu) = gpu() else { return };
    let blue = [0.2, 0.6, 0.8, 1.0];
    let orange = [0.9, 0.4, 0.2, 1.0];
    for (blend, ae) in [
        (BlendMode::Normal, [51, 153, 204]),
        (BlendMode::Screen, [235, 194, 214]),
        (BlendMode::Overlay, [215, 122, 81]),
    ] {
        let mut top = ShapeGroup::new()
            .with(rect(280.0, 180.0, -70.0, 0.0))
            .with(fill(blue));
        top.blend = blend;
        let below = ShapeGroup::new()
            .with(rect(280.0, 180.0, 70.0, 0.0))
            .with(fill(orange));
        let root = ShapeGroup::new()
            .with(ShapeItem::Group(top))
            .with(ShapeItem::Group(below));
        let (img, r) = render(&gpu, &root, IRect::new(-20, -20, 20, 20), 1.0);
        let got = at(&img, r, 0, 0);
        assert!(
            got[..3].iter().zip(ae).all(|(&g, a)| g.abs_diff(a) <= 2) && got[3] == 255,
            "{blend:?}: {got:?}, AE {ae:?}"
        );
    }
}

/// The modes Vello has no mix for, drawn in passes (AE 26.2.1, 8 bpc, a
/// rectangle over another where they overlap; at 100 % and 50 % group
/// opacity on darker colours).
#[test]
fn group_blend_modes_drawn_in_passes_match_ae() {
    let Some(gpu) = gpu() else { return };
    let draw = |blend: BlendMode, top: [f32; 4], below: [f32; 4], opacity: f64| {
        let mut over = ShapeGroup::new()
            .with(rect(280.0, 180.0, -70.0, 0.0))
            .with(fill(top));
        over.blend = blend;
        over.transform.opacity = opacity;
        let under = ShapeGroup::new()
            .with(rect(280.0, 180.0, 70.0, 0.0))
            .with(fill(below));
        let root = ShapeGroup::new()
            .with(ShapeItem::Group(over))
            .with(ShapeItem::Group(under));
        let (img, r) = render(&gpu, &root, IRect::new(-100, -20, 20, 20), 1.0);
        // Overlap, and the top rectangle alone (over transparency).
        (at(&img, r, 0, 0), at(&img, r, -90, 0))
    };
    let (blue, orange) = ([0.2, 0.6, 0.8, 1.0], [0.9, 0.4, 0.2, 1.0]);
    let (slate, brown) = ([0.2, 0.3, 0.4, 1.0], [0.5, 0.3, 0.1, 1.0]);
    let cases = [
        (BlendMode::LinearBurn, [26, 0, 0], [0, 0, 0], [64, 38, 13]),
        (
            BlendMode::DarkerColor,
            [51, 153, 204],
            [51, 77, 102],
            [89, 77, 64],
        ),
        (
            BlendMode::Add,
            [255, 255, 255],
            [179, 154, 128],
            [154, 116, 77],
        ),
        (
            BlendMode::LighterColor,
            [230, 102, 51],
            [128, 77, 26],
            [128, 77, 26],
        ),
        (
            BlendMode::LinearLight,
            [76, 152, 203],
            [0, 0, 0],
            [64, 38, 13],
        ),
        (
            BlendMode::VividLight,
            [192, 127, 128],
            [0, 0, 0],
            [64, 38, 13],
        ),
        (
            BlendMode::PinLight,
            [102, 102, 152],
            [102, 77, 26],
            [115, 77, 26],
        ),
        (BlendMode::HardMix, [255, 0, 0], [0, 0, 0], [64, 38, 13]),
    ];
    let near = |got: [u8; 4], want: [u8; 3]| {
        got[..3].iter().zip(want).all(|(&g, w)| g.abs_diff(w) <= 2) && got[3] == 255
    };
    for (blend, first, dark, half) in cases {
        for (top, below, opacity, want) in [
            (blue, orange, 100.0, first),
            (slate, brown, 100.0, dark),
            (slate, brown, 50.0, half),
        ] {
            let (overlap, alone) = draw(blend, top, below, opacity);
            assert!(
                near(overlap, want),
                "{blend:?} {opacity} %: {overlap:?}, AE {want:?}"
            );
            let own = top.map(|c| (c * 255.0).round() as u8);
            assert!(
                opacity < 100.0 || near(alone, [own[0], own[1], own[2]]),
                "{blend:?} alone: {alone:?}"
            );
        }
    }
    // What is drawn above it covers the result like anything else.
    let mut burn = ShapeGroup::new()
        .with(rect(280.0, 180.0, -70.0, 0.0))
        .with(fill(slate));
    burn.blend = BlendMode::LinearBurn;
    let root = ShapeGroup::new()
        .with(rect(20.0, 20.0, 0.0, 0.0))
        .with(fill(RED))
        .with(ShapeItem::Group(burn))
        .with(ShapeItem::Group(
            ShapeGroup::new()
                .with(rect(280.0, 180.0, 70.0, 0.0))
                .with(fill(brown)),
        ));
    let (img, r) = render(&gpu, &root, IRect::new(-20, -20, 20, 20), 1.0);
    assert_eq!(at(&img, r, 0, 0), [255, 0, 0, 255]);
    assert!(
        near(at(&img, r, 15, 0), [0, 0, 0]),
        "{:?}",
        at(&img, r, 15, 0)
    );
    // Placed in the comp (the shape layer's transform, here a move): the same.
    let source = ShapeSource::new(Arc::new(VectorScene::from_group(&root)));
    let bounds = IRect::new(80, 30, 120, 70);
    let placed = source.placed([1., 0., 0., 1., 100., 50.], bounds).unwrap();
    let request = SourceRequest {
        roi: bounds,
        scale: 1.0,
        time: Time::ZERO,
    };
    let image = testing::render_source(&gpu, placed.as_ref(), &request).unwrap();
    let texels = testing::read_pixels(&gpu, &image).unwrap();
    let [w, _] = image.texel_size();
    let texel = |x: u32, y: u32| texels[(y * w + x) as usize].map(|v| (v * 255.0).round() as u8);
    assert_eq!(texel(20, 20), [255, 0, 0, 255]);
    assert!(near(texel(35, 20), [0, 0, 0]), "{:?}", texel(35, 20));
}

/// On the frame where a flat vector becomes a model, compare the whole frame,
/// including both sides of each edge and the transparent surround.
#[test]
fn orthographic_cel_matches_vector_fill() {
    use bae_model::PrimPath;
    use bae_render::{
        CustomContent, LayerContent, ModelRef, OutputAlpha, RenderComp, RenderLayer, RenderRequest,
        Renderer,
        camera::{Camera, OrthoView},
        model::ModelFile,
        toon::Palette,
    };
    use bae_vector::render::ShapeProvider;
    use glam::{DMat4, DVec3};
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    r.providers_mut().register(Arc::new(ShapeProvider::new()));
    let path = |s: &str| PrimPath::new(s).unwrap();
    let mut frame = RenderComp::new(path("/comps/match"), 128, 96);
    let center = DVec3::new(64., 48., 0.);
    frame.camera = Some(Camera::orthographic(OrthoView::Front, center, 1.));
    let srgb = [39., 123., 201., 255.].map(|n| n / 255.);
    let board = ShapeGroup::new()
        .with(rect(80., 40., 64., 48.))
        .with(fill(srgb));
    let drawing = path("/comps/match/layers/vector");
    frame.layers.push(RenderLayer::new(
        drawing.clone(),
        LayerContent::Custom(CustomContent {
            provider: bae_vector::SHAPE_PROVIDER.into(),
            prim: drawing,
            size: Some([128, 96]),
            hash: 1,
            data: Arc::new(VectorScene::from_group(&board)),
        }),
    ));
    let mut read = |comp: &RenderComp| {
        let picture = r.render_frame(comp, &RenderRequest::full()).unwrap();
        assert!(
            !picture.incomplete && picture.warnings.is_empty(),
            "{:?}",
            picture.warnings
        );
        r.read_rgba8(&picture, OutputAlpha::Premultiplied)
            .unwrap()
            .data
    };
    let vector = read(&frame);
    let file =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../bae-render/tests/models/box.glb");
    let mut layer = RenderLayer::new(
        path("/comps/match/layers/cel"),
        LayerContent::Model(ModelRef {
            asset: path("/assets/box"),
            file: Some(ModelFile::from(file.as_path())),
            playing: None,
        }),
    );
    // The test box measures 2 x 1 x 3 model units.
    layer.matrix_3d = Some(
        DMat4::from_translation(center)
            * DMat4::from_scale(DVec3::splat(40. / bae_render::model::UNIT_PIXELS)),
    );
    layer.toon = Palette::parse(r##"{"*":{"bands":["#277BC9","#277BC9"]}}"##, 0.).map(Arc::new);
    frame.layers = vec![layer];
    let model = read(&frame);
    let mid = 4 * (48 * 128 + 64);
    assert_eq!(vector.len(), model.len());
    assert_eq!(model[mid + 3], 255);
    assert_eq!(&model[..4], &[0; 4]);
    let delta = vector
        .iter()
        .zip(&model)
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap();
    eprintln!(
        "vector {:?}, cel {:?}, max RGBA difference {delta}",
        &vector[mid..mid + 4],
        &model[mid..mid + 4]
    );
    assert!(
        delta <= 1,
        "first differing channel {:?}",
        vector
            .iter()
            .zip(&model)
            .position(|(a, b)| a.abs_diff(*b) > 1)
    );
}
