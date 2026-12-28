//! GPU rendering against a CPU reference of AE's compositing formulas
//! (docs/spec/ae/compositing-3d-color.md AE-CMP-012/031/032/034).

use std::sync::Arc;

use bae_gpu::GpuContext;
use bae_model::{PrimPath, Time};
use bae_render::{
    BitDepth, BlendMode, IRect, LayerContent, OutputAlpha, RenderComp, RenderLayer, RenderRequest,
    Renderer, Resolution, TrackMatte, TrackMatteMode,
};
use glam::{DAffine2, DVec2};

fn gpu() -> Option<Arc<GpuContext>> {
    bae_gpu::testing::shared_context()
}

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

fn solid(name: &str, color: [f32; 4], size: [u32; 2], at: [f64; 2]) -> RenderLayer {
    let mut l = RenderLayer::new(
        p(&format!("/comps/main/layers/{name}")),
        LayerContent::Solid {
            color,
            width: size[0],
            height: size[1],
        },
    );
    l.transform = DAffine2::from_translation(DVec2::new(at[0], at[1]));
    l
}

struct Image {
    w: u32,
    data: Vec<u8>,
}

impl Image {
    fn px(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.w + x) * 4) as usize;
        self.data[i..i + 4].try_into().unwrap()
    }
}

fn render(r: &mut Renderer, comp: &RenderComp, req: &RenderRequest, alpha: OutputAlpha) -> Image {
    let frame = r.render_frame(comp, req).unwrap();
    let img = r.read_rgba8(&frame, alpha).unwrap();
    Image {
        w: img.width,
        data: img.data,
    }
}

#[path = "ae/blend_reference.rs"]
mod blend_reference;

fn close(a: [u8; 4], b: [u8; 4], tol: u8) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= tol)
}

#[test]
fn output_targets_reuse_only_the_returned_storage() {
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::with_config(
        gpu.clone(),
        bae_render::RendererConfig {
            frame_cache_bytes: 0,
            ..Default::default()
        },
    );
    let comp = RenderComp::new(p("/comps/main"), 64, 48);
    let frame = renderer
        .render_frame(&comp, &RenderRequest::full())
        .unwrap();
    let target = renderer.output_texture(&frame, OutputAlpha::Over([1.0, 0.0, 0.0]), None);
    let spare = renderer.output_texture(&frame, OutputAlpha::Straight, None);
    let storage = spare.view().texture().clone();
    let (_, spare) = renderer
        .render_frame_output(
            &comp,
            &RenderRequest::full(),
            None,
            OutputAlpha::Over([0.0, 0.0, 1.0]),
            Some(spare),
        )
        .unwrap();
    assert_eq!(spare.view().texture(), &storage);
    assert_ne!(target.view().texture(), &storage);
    let pixels =
        |texture: &bae_gpu::wgpu::Texture| bae_gpu::transfer::read_texture(&gpu, texture).unwrap();
    assert_eq!(
        pixels(target.view().texture()).pixel(0, 0),
        [255, 0, 0, 255]
    );
    assert_eq!(pixels(spare.view().texture()).pixel(0, 0), [0, 0, 255, 255]);
    let half = renderer
        .render_frame(
            &comp,
            &RenderRequest {
                resolution: Resolution::Half,
                ..RenderRequest::full()
            },
        )
        .unwrap();
    let resized = renderer.output_texture(&half, OutputAlpha::Straight, Some(spare));
    assert_eq!(resized.size(), [32, 24]);
    assert_ne!(resized.view().texture(), &storage);
    assert_eq!(renderer.frame_cache().stats().entries, 0);
    renderer.set_frame_cache_budget(1 << 20);
    renderer
        .render_frame(&comp, &RenderRequest::full())
        .unwrap();
    let (cached, output) = renderer
        .render_frame_output(
            &comp,
            &RenderRequest::full(),
            None,
            OutputAlpha::Over([0.0, 1.0, 0.0]),
            Some(target),
        )
        .unwrap();
    assert!(cached.from_cache);
    assert_eq!(
        pixels(output.view().texture()).pixel(0, 0),
        [0, 255, 0, 255]
    );
}

#[test]
fn solids_are_pixel_exact_and_cover_their_rectangles() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut comp = RenderComp::new(p("/comps/main"), 64, 48);
    comp.layers
        .push(solid("a", [1.0, 0.0, 0.0, 1.0], [20, 10], [10.0, 5.0]));
    let img = render(&mut r, &comp, &RenderRequest::full(), OutputAlpha::Straight);
    assert_eq!(img.px(10, 5), [255, 0, 0, 255]);
    assert_eq!(img.px(29, 14), [255, 0, 0, 255]);
    assert_eq!(img.px(9, 5), [0, 0, 0, 0]);
    assert_eq!(img.px(30, 14), [0, 0, 0, 0]);
    assert_eq!(img.px(10, 15), [0, 0, 0, 0]);

    // Half-pixel offset: edge pixels are half covered (box filter, like AE's resampling).
    comp.layers[0].transform = DAffine2::from_translation(DVec2::new(10.5, 5.0));
    let img = render(
        &mut r,
        &comp,
        &RenderRequest::full(),
        OutputAlpha::Premultiplied,
    );
    assert_eq!(img.px(10, 6), [128, 0, 0, 128]);
    assert_eq!(img.px(11, 6), [255, 0, 0, 255]);
    assert_eq!(img.px(30, 6), [128, 0, 0, 128]);
}

#[test]
fn rotated_layer_coverage_sums_to_its_area() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut comp = RenderComp::new(p("/comps/main"), 100, 100);
    let mut l = solid("a", [1.0; 4], [40, 40], [0.0, 0.0]);
    l.transform = DAffine2::from_translation(DVec2::new(50.0, 50.0))
        * DAffine2::from_angle(30f64.to_radians())
        * DAffine2::from_translation(DVec2::new(-20.0, -20.0));
    comp.layers.push(l);
    let img = render(
        &mut r,
        &comp,
        &RenderRequest::full(),
        OutputAlpha::Premultiplied,
    );
    let total: f64 = img
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| f64::from(p[3]) / 255.0)
        .sum();
    assert!((total - 1600.0).abs() < 8.0, "coverage {total}");
}

#[test]
fn screened_precomps_keep_their_individual_bounds_and_opacity() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut sub = RenderComp::new(p("/comps/sub"), 9, 7);
    sub.layers = vec![solid("tile", [0.5, 0.25, 1., 0.5], [9, 7], [0., 0.])];
    let sub = Arc::new(sub);
    let screen = |name: &str, x, opacity| {
        let mut l = RenderLayer::new(
            p(&format!("/comps/main/layers/{name}")),
            LayerContent::Comp(sub.clone()),
        );
        l.transform = DAffine2::from_translation(DVec2::new(x, 0.));
        l.opacity = opacity;
        l.blend_mode = BlendMode::Screen;
        l
    };
    let mut c = RenderComp::new(p("/comps/main"), 17, 7);
    c.layers = vec![
        screen("a", 1., 0.5),
        screen("b", 7., 1.),
        solid("back", [0.25, 0., 0.5, 1.], [17, 7], [0., 0.]),
    ];
    let img = render(
        &mut r,
        &c,
        &RenderRequest::full(),
        OutputAlpha::Premultiplied,
    );
    for x in 0..17 {
        let a = if (1..10).contains(&x) { 0.25 } else { 0. };
        let b = if (7..16).contains(&x) { 0.5 } else { 0. };
        let expected = 1. - 0.5 * (1. - a) * (1. - b);
        assert!(
            (f64::from(img.px(x, 3)[2]) - 255. * expected).abs() <= 1.,
            "x={x}"
        );
    }
}

#[test]
fn blend_modes_match_the_reference() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu.clone());
    for depth in [BitDepth::Bpc8, BitDepth::Bpc16, BitDepth::Float32] {
        for mode in BlendMode::ALL {
            let pairs = [
                ([0.25, 0.75, 1., 1.], [0., 0.50, 0.75, 1.], 1.),
                ([0.75, 0.375, 0.125, 0.5], [0.25, 0.625, 0.875, 0.75], 0.75),
                ([0.25, 0.25, 0.25, 1.], [0.625, 0., 0.25, 0.5], 1.),
            ];
            for (backdrop, src, opacity) in pairs {
                let mut comp = RenderComp::new(p("/comps/main"), 4, 4);
                let mut top = solid("top", src, [4, 4], [0., 0.]);
                top.blend_mode = mode;
                top.opacity = opacity;
                comp.layers = vec![top, solid("bottom", backdrop, [4, 4], [0., 0.])];
                let frame = r
                    .render_frame(
                        &comp,
                        &RenderRequest {
                            depth,
                            ..Default::default()
                        },
                    )
                    .unwrap();
                let pixels = bae_render::testing::read_pixels(&gpu, &frame.image).unwrap();
                for (idx, got) in pixels.iter().enumerate() {
                    let random = blend_reference::random(
                        idx as u32 % 4,
                        idx as u32 / 4,
                        comp.layers[0].path.as_str(),
                        0,
                    );
                    let want = blend_reference::pixel(mode, src, opacity, backdrop, depth, random);
                    for c in 0..4 {
                        assert!(
                            (want[c] - got[c]).abs() <= 0.002 * want[c].abs().max(1.),
                            "{mode} {depth:?} {src:?} over {backdrop:?}: {got:?} vs {want:?}"
                        );
                    }
                }
            }
        }
    }
}

/// AE 26.2.1 (measured, 8 bpc): Darker and Lighter Color compare how light the
/// colours are, rounded, not the sums of their channels; as light as what is
/// below, that stays. The layer, what is below it, and whether the layer shows.
#[test]
fn darker_and_lighter_color_compare_light_as_ae() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    #[rustfmt::skip]
    let pairs: [([u8; 3], [u8; 3], bool, bool); 14] = [
        ([57, 190, 240], [126, 194, 52], true, false),
        ([188, 151, 18], [221, 46, 106], false, true),
        ([215, 150, 72], [232, 86, 232], false, true),
        ([0, 195, 55], [166, 72, 166], false, true),
        ([194, 196, 81], [133, 154, 254], false, true),
        ([73, 244, 12], [62, 227, 125], false, false),
        ([64, 153, 144], [172, 151, 13], true, false),
        ([42, 251, 108], [71, 192, 181], false, true),
        ([73, 244, 12], [62, 227, 125], false, false),
        ([205, 186, 159], [94, 239, 185], false, false),
        ([210, 86, 23], [17, 179, 48], false, false),
        ([130, 183, 14], [238, 127, 26], true, false),
        ([57, 190, 240], [126, 194, 52], true, false),
        ([238, 104, 10], [227, 103, 33], false, true),
    ];
    for (top, below, darker, lighter) in pairs {
        for (mode, shows) in [
            (BlendMode::DarkerColor, darker),
            (BlendMode::LighterColor, lighter),
        ] {
            let color = |c: [u8; 3]| {
                let [r, g, b] = c.map(|v| f32::from(v) / 255.);
                [r, g, b, 1.]
            };
            let mut comp = RenderComp::new(p("/comps/main"), 4, 4);
            let mut layer = solid("top", color(top), [4, 4], [0., 0.]);
            layer.blend_mode = mode;
            comp.layers = vec![layer, solid("bottom", color(below), [4, 4], [0., 0.])];
            let image = render(&mut r, &comp, &RenderRequest::full(), OutputAlpha::Straight);
            let [r, g, b] = if shows { top } else { below };
            let got = image.px(1, 1);
            assert!(
                close(got, [r, g, b, 255], 1),
                "{mode} {top:?} over {below:?}: {got:?}"
            );
        }
    }
}

#[test]
fn clamped_add_differs_from_float_add() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut comp = RenderComp::new(p("/comps/main"), 4, 4);
    let mut top = solid("top", [0.8, 0.8, 0.8, 1.0], [4, 4], [0.0, 0.0]);
    top.blend_mode = BlendMode::Add;
    comp.layers.push(top);
    let mut mid = solid("mid", [0.8, 0.8, 0.8, 1.0], [4, 4], [0.0, 0.0]);
    mid.blend_mode = BlendMode::Multiply;
    comp.layers.push(mid);
    comp.layers
        .push(solid("bottom", [0.5, 0.5, 0.5, 1.0], [4, 4], [0.0, 0.0]));
    // 8 bpc: 0.5·0.8 = 0.4, + 0.8 → 1.0 (clamped). Float keeps 1.2, shown as 255 too,
    // so check the clamp through a following multiply instead.
    let mut over = solid("over", [0.5, 0.5, 0.5, 1.0], [4, 4], [0.0, 0.0]);
    over.blend_mode = BlendMode::Multiply;
    comp.layers.insert(0, over);
    let clamped = render(&mut r, &comp, &RenderRequest::full(), OutputAlpha::Straight);
    let float = render(
        &mut r,
        &comp,
        &RenderRequest {
            depth: BitDepth::Float32,
            ..RenderRequest::full()
        },
        OutputAlpha::Straight,
    );
    assert!(
        close(clamped.px(1, 1), [128, 128, 128, 255], 1),
        "{:?}",
        clamped.px(1, 1)
    );
    assert!(
        close(float.px(1, 1), [153, 153, 153, 255], 1),
        "{:?}",
        float.px(1, 1)
    );
}

#[test]
fn track_mattes_alpha_and_luma() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut comp = RenderComp::new(p("/comps/main"), 20, 10);
    // Matte: left half white at 50 % opacity, eye off.
    let mut matte = solid("matte", [1.0, 1.0, 1.0, 1.0], [10, 10], [0.0, 0.0]);
    matte.visible = false;
    matte.opacity = 0.5;
    comp.layers.push(matte);
    let mut fill = solid("fill", [0.0, 1.0, 0.0, 1.0], [20, 10], [0.0, 0.0]);
    fill.track_matte = Some(TrackMatte {
        layer: 0,
        mode: TrackMatteMode::Alpha,
    });
    comp.layers.push(fill);
    let img = render(
        &mut r,
        &comp,
        &RenderRequest::full(),
        OutputAlpha::Premultiplied,
    );
    assert!(
        close(img.px(2, 5), [0, 128, 0, 128], 1),
        "{:?}",
        img.px(2, 5)
    );
    assert_eq!(img.px(15, 5), [0, 0, 0, 0]);

    comp.layers[1].track_matte = Some(TrackMatte {
        layer: 0,
        mode: TrackMatteMode::AlphaInverted,
    });
    let img = render(
        &mut r,
        &comp,
        &RenderRequest::full(),
        OutputAlpha::Premultiplied,
    );
    assert!(close(img.px(2, 5), [0, 128, 0, 128], 1));
    assert_eq!(img.px(15, 5), [0, 255, 0, 255]);

    // Luma: a 40 % grey opaque matte → 0.4; inverted → 0.6 (and 1 outside the matte).
    comp.layers[0].opacity = 1.0;
    comp.layers[0].content = LayerContent::Solid {
        color: [0.4, 0.4, 0.4, 1.0],
        width: 10,
        height: 10,
    };
    comp.layers[1].track_matte = Some(TrackMatte {
        layer: 0,
        mode: TrackMatteMode::Luma,
    });
    let img = render(
        &mut r,
        &comp,
        &RenderRequest::full(),
        OutputAlpha::Premultiplied,
    );
    assert!(
        close(img.px(2, 5), [0, 102, 0, 102], 1),
        "{:?}",
        img.px(2, 5)
    );
    assert_eq!(img.px(15, 5), [0, 0, 0, 0]);
    comp.layers[1].track_matte = Some(TrackMatte {
        layer: 0,
        mode: TrackMatteMode::LumaInverted,
    });
    let img = render(
        &mut r,
        &comp,
        &RenderRequest::full(),
        OutputAlpha::Premultiplied,
    );
    assert!(
        close(img.px(2, 5), [0, 153, 0, 153], 1),
        "{:?}",
        img.px(2, 5)
    );
    assert_eq!(img.px(15, 5), [0, 255, 0, 255]);
}

#[test]
fn preserve_transparency_keeps_backdrop_alpha() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut comp = RenderComp::new(p("/comps/main"), 20, 10);
    let mut top = solid("top", [1.0, 0.0, 0.0, 1.0], [20, 10], [0.0, 0.0]);
    top.preserve_transparency = true;
    comp.layers.push(top);
    comp.layers
        .push(solid("bottom", [0.0, 0.0, 1.0, 0.5], [10, 10], [0.0, 0.0]));
    let img = render(
        &mut r,
        &comp,
        &RenderRequest::full(),
        OutputAlpha::Premultiplied,
    );
    assert!(
        close(img.px(2, 5), [128, 0, 0, 128], 1),
        "{:?}",
        img.px(2, 5)
    );
    assert_eq!(img.px(15, 5), [0, 0, 0, 0]);
}

#[test]
fn precomps_half_resolution_roi_and_cache() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut inner = RenderComp::new(p("/comps/inner"), 40, 40);
    inner.layers.push(RenderLayer {
        path: p("/comps/inner/layers/a"),
        ..solid("a", [0.0, 0.0, 1.0, 1.0], [20, 20], [0.0, 0.0])
    });
    let mut comp = RenderComp::new(p("/comps/main"), 80, 80);
    let mut pre = RenderLayer::new(
        p("/comps/main/layers/pre"),
        LayerContent::Comp(Arc::new(inner)),
    );
    pre.transform = DAffine2::from_translation(DVec2::new(40.0, 40.0))
        * DAffine2::from_scale(DVec2::splat(2.0));
    comp.layers.push(pre);
    let img = render(&mut r, &comp, &RenderRequest::full(), OutputAlpha::Straight);
    // Magnified 2×, the nested raster's edges ramp over one source texel (two
    // pixels), like AE's bilinear resampling with a transparent border: the corner
    // pixel is 0.75² covered (AE renders 143 here too, see tests/ae).
    assert!(
        close(img.px(40, 40), [0, 0, 255, 143], 1),
        "{:?}",
        img.px(40, 40)
    );
    assert_eq!(img.px(42, 42), [0, 0, 255, 255]);
    assert_eq!(img.px(77, 77), [0, 0, 255, 255]);
    assert_eq!(img.px(37, 42), [0, 0, 0, 0]);
    // Inside, the solid's edge (at 20 of 40) is softened by bilinear filtering.
    assert!(
        close(img.px(79, 79), [0, 0, 255, 143], 1),
        "{:?}",
        img.px(79, 79)
    );

    let half = RenderRequest {
        resolution: Resolution::Half,
        ..RenderRequest::full()
    };
    let frame = r.render_frame(&comp, &half).unwrap();
    assert_eq!(frame.image.rect, IRect::new(0, 0, 80, 80));
    assert_eq!(frame.image.texel_size(), [40, 40]);
    let img = render(&mut r, &comp, &half, OutputAlpha::Straight);
    assert_eq!(img.px(21, 21), [0, 0, 255, 255]);
    assert_eq!(img.px(18, 21), [0, 0, 0, 0]);

    let roi = RenderRequest {
        roi: Some(IRect::new(30, 30, 50, 50)),
        ..RenderRequest::full()
    };
    let frame = r.render_frame(&comp, &roi).unwrap();
    assert_eq!(frame.image.rect, IRect::new(30, 30, 50, 50));
    let img = render(&mut r, &comp, &roi, OutputAlpha::Straight);
    assert_eq!(img.px(7, 12), [0, 0, 0, 0]);
    assert_eq!(img.px(13, 13), [0, 0, 255, 255]);

    // Second render of the same frame comes from the cache; a change misses it.
    let again = r.render_frame(&comp, &RenderRequest::full()).unwrap();
    assert!(again.from_cache);
    comp.layers[0].opacity = 0.5;
    assert!(
        !r.render_frame(&comp, &RenderRequest::full())
            .unwrap()
            .from_cache
    );
    assert_eq!(r.cached_frames(&p("/comps/main")), vec![Time::ZERO]);
}

/// AE's Best-quality minification (measured in AE 26.2.1 from 10 to 80 %, off
/// the pixel grid, rotated, anisotropic): each pixel averages the source over
/// a box of 1 / scale texels around its centre, texels weighted by the area
/// it covers. One-pixel stripes nested at 80 % show it: a grid of taps cannot.
#[test]
fn minified_layers_average_the_area_under_each_pixel() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut inner = RenderComp::new(p("/comps/inner"), 40, 40);
    for i in 0..20 {
        let mut column = solid(&format!("c{i}"), [1.0; 4], [1, 40], [f64::from(2 * i), 0.0]);
        column.path = p(&format!("/comps/inner/layers/c{i}"));
        inner.layers.push(column);
    }
    let mut comp = RenderComp::new(p("/comps/main"), 64, 64);
    let mut pre = RenderLayer::new(
        p("/comps/main/layers/pre"),
        LayerContent::Comp(Arc::new(inner)),
    );
    let (at, scale) = (10.3, 0.8);
    pre.transform = DAffine2::from_translation(DVec2::new(at, 10.0))
        * DAffine2::from_scale(DVec2::splat(scale));
    comp.layers.push(pre);
    let img = render(&mut r, &comp, &RenderRequest::full(), OutputAlpha::Straight);
    for x in 12..40u32 {
        let u = (f64::from(x) + 0.5 - at) / scale;
        let (a, b) = (u - 0.5 / scale, u + 0.5 / scale);
        let white: f64 = (0..20)
            .map(|i| (b.min(f64::from(2 * i + 1)) - a.max(f64::from(2 * i))).max(0.0))
            .sum();
        let alpha = (255.0 * white * scale).round() as u8;
        let got = img.px(x, 20);
        assert!(
            close(got, [255, 255, 255, alpha], 1),
            "x {x}: {got:?}, AE {alpha}"
        );
    }
}

#[cfg(feature = "media")]
#[test]
fn footage_png_is_sampled_with_straight_alpha_premultiplied() {
    let Some(gpu) = gpu() else { return };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("img.png");
    // 4×2: left half opaque red, right half 50 % green (straight alpha).
    let mut data = Vec::new();
    for _y in 0..2 {
        for x in 0..4 {
            data.extend_from_slice(if x < 2 {
                &[255, 0, 0, 255]
            } else {
                &[0, 255, 0, 128]
            });
        }
    }
    bae_render::png_out::write_rgba8(
        &path,
        &bae_gpu::transfer::ImageData {
            width: 4,
            height: 2,
            format: bae_gpu::wgpu::TextureFormat::Rgba8Unorm,
            bytes_per_row: 16,
            data,
        },
    )
    .unwrap();
    let mut r = Renderer::new(gpu);
    let mut comp = RenderComp::new(p("/comps/main"), 8, 4);
    let mut l = RenderLayer::new(
        p("/comps/main/layers/img"),
        LayerContent::Footage(bae_render::FootageRef {
            asset: p("/assets/img"),
            name: "img".into(),
            psd_layer: None,
            file_revision: 0,
            file: Some(path),
            size: None,
            alphabetical: false,
            range: None,
            source_time: Time::ZERO,
            sequence: None,
            blend: None,
            pass: None,
            proxy_of: None,
            color: Default::default(),
        }),
    );
    l.transform = DAffine2::from_translation(DVec2::new(2.0, 1.0));
    comp.layers.push(l);
    let frame = r.render_frame(&comp, &RenderRequest::full()).unwrap();
    assert!(frame.warnings.is_empty(), "{:?}", frame.warnings);
    let img = r.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
    let img = Image {
        w: img.width,
        data: img.data,
    };
    assert_eq!(img.px(2, 1), [255, 0, 0, 255]);
    assert!(
        close(img.px(5, 2), [0, 255, 0, 128], 1),
        "{:?}",
        img.px(5, 2)
    );
    assert_eq!(img.px(1, 1), [0, 0, 0, 0]);
}

/// A file changed on disk and reloaded (File ▸ Reload Footage, or the
/// automatic reload when the app comes back: both raise the item's file
/// revision) is read again by every renderer on the GPU, though they share
/// one media library: each drops that library's decoders and frames of the
/// file when it sees the new revision. The window does not drop them itself.
#[cfg(feature = "media")]
#[test]
fn a_reloaded_file_is_read_again_by_every_renderer() {
    let Some(gpu) = gpu() else { return };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plate.png");
    let write = |rgba: [u8; 4]| {
        bae_render::png_out::write_rgba8(
            &path,
            &bae_gpu::transfer::ImageData {
                width: 2,
                height: 2,
                format: bae_gpu::wgpu::TextureFormat::Rgba8Unorm,
                bytes_per_row: 8,
                data: rgba.repeat(4),
            },
        )
        .unwrap();
    };
    let comp = |revision: i64| {
        let mut comp = RenderComp::new(p("/comps/main"), 2, 2);
        comp.layers.push(RenderLayer::new(
            p("/comps/main/layers/plate"),
            LayerContent::Footage(bae_render::FootageRef {
                asset: p("/assets/plate"),
                name: "plate".into(),
                psd_layer: None,
                file_revision: revision,
                file: Some(path.clone()),
                size: None,
                alphabetical: false,
                range: None,
                source_time: Time::ZERO,
                sequence: None,
                blend: None,
                pass: None,
                proxy_of: None,
                color: Default::default(),
            }),
        ));
        comp
    };
    let pixel = |r: &mut Renderer, revision: i64| {
        let frame = r
            .render_frame(&comp(revision), &RenderRequest::full())
            .unwrap();
        r.read_rgba8(&frame, OutputAlpha::Straight).unwrap().data[..4].to_vec()
    };
    let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
    write(red);
    let mut viewer = Renderer::new(gpu.clone());
    let mut playback = Renderer::new(gpu);
    assert!(Arc::ptr_eq(
        viewer.media_library(),
        playback.media_library()
    ));
    assert_eq!(pixel(&mut viewer, 0), red);
    write(blue);
    // Not reloaded: the library still has the old frame.
    assert_eq!(pixel(&mut playback, 0), red);
    // Reloaded: both read the new file.
    assert_eq!(pixel(&mut viewer, 1), blue);
    assert_eq!(pixel(&mut playback, 1), blue);
}

/// A movie decodes at half size at Half resolution (each texel two layer
/// pixels) and lands where it does at Full.
#[cfg(all(feature = "media", any(target_vendor = "apple", windows)))]
#[test]
fn movie_footage_decodes_downscaled_at_half_resolution() {
    use bae_media::{
        AlphaMode, ColorInfo, CpuFrame, EncodeSettings, FrameRate, MediaEncoders, PixelAspect,
        PixelFormat, VideoCodec,
    };
    let Some(gpu) = gpu() else { return };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(if cfg!(windows) {
        "clip.mp4"
    } else {
        "clip.mov"
    });
    // 128×64: left half red, right half blue.
    let (w, h) = (128u32, 64u32);
    let settings = EncodeSettings::new(&path, VideoCodec::H264, w, h, FrameRate::new(30, 1));
    let mut writer = MediaEncoders::builtin().create(&settings).unwrap();
    let data: Vec<u8> = (0..w * h)
        .flat_map(|i| {
            if i % w < w / 2 {
                [0, 0, 255, 255]
            } else {
                [255, 0, 0, 255]
            }
        })
        .collect();
    for _ in 0..2 {
        writer
            .push_frame_owned(CpuFrame {
                width: w,
                height: h,
                format: PixelFormat::Bgra8,
                data: data.clone(),
                alpha: AlphaMode::Opaque,
                color: ColorInfo::srgb(),
                pixel_aspect: PixelAspect::SQUARE,
            })
            .unwrap();
    }
    writer.finish().unwrap();
    let mut r = Renderer::new(gpu);
    let mut comp = RenderComp::new(p("/comps/main"), w, h);
    comp.layers.push(RenderLayer::new(
        p("/comps/main/layers/clip"),
        LayerContent::Footage(bae_render::FootageRef {
            asset: p("/assets/clip"),
            name: "clip".into(),
            psd_layer: None,
            file_revision: 0,
            file: Some(path),
            size: None,
            alphabetical: false,
            range: None,
            source_time: Time::ZERO,
            sequence: None,
            blend: None,
            pass: None,
            proxy_of: None,
            color: Default::default(),
        }),
    ));
    for (resolution, s) in [(Resolution::Full, 1), (Resolution::Half, 2)] {
        let req = RenderRequest {
            resolution,
            ..RenderRequest::full()
        };
        let frame = r.render_frame(&comp, &req).unwrap();
        assert!(frame.warnings.is_empty(), "{:?}", frame.warnings);
        let img = r.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
        assert_eq!((img.width, img.height), (w / s, h / s));
        let img = Image {
            w: img.width,
            data: img.data,
        };
        for (x, expected) in [(8, [255, 0, 0, 255]), (w - 8, [0, 0, 255, 255])] {
            let px = img.px(x / s, h / 2 / s);
            assert!(close(px, expected, 40), "{resolution:?} x={x}: {px:?}");
        }
    }
}

/// Renderers on one GPU (the viewer, playback, the live preview) decode
/// footage through one library: one set of movie decoders and one frame
/// cache, not one of each per renderer.
#[cfg(all(feature = "media", any(target_vendor = "apple", windows)))]
#[test]
fn renderers_on_one_gpu_share_footage_decoders() {
    use bae_media::{
        AlphaMode, ColorInfo, CpuFrame, EncodeSettings, FrameRate, MediaEncoders, OpenOptions,
        PixelAspect, PixelFormat, VideoCodec,
    };
    let Some(gpu) = gpu() else { return };
    let dir = tempfile::tempdir().unwrap();
    // 128×64: Media Foundation's H.264 encoder takes no smaller frames.
    let (w, h, rate) = (128u32, 64u32, FrameRate::new(30, 1));
    let mut paths = Vec::new();
    for i in 0..3 {
        let path = dir.path().join(format!(
            "clip{i}.{}",
            if cfg!(windows) { "mp4" } else { "mov" }
        ));
        let settings = EncodeSettings::new(&path, VideoCodec::H264, w, h, rate);
        let mut writer = match MediaEncoders::builtin().create(&settings) {
            Ok(writer) => writer,
            Err(error) => {
                println!("skipped: the platform cannot write the test movie ({error})");
                return;
            }
        };
        for frame in 0..30u8 {
            writer
                .push_frame_owned(CpuFrame {
                    width: w,
                    height: h,
                    format: PixelFormat::Bgra8,
                    data: vec![frame * 8; (w * h * 4) as usize],
                    alpha: AlphaMode::Opaque,
                    color: ColorInfo::srgb(),
                    pixel_aspect: PixelAspect::SQUARE,
                })
                .unwrap();
        }
        writer.finish().unwrap();
        paths.push(path);
    }
    let comp_at = |frame: i64| {
        let mut comp = RenderComp::new(p("/comps/main"), w, h);
        for (i, path) in paths.iter().enumerate() {
            comp.layers.push(RenderLayer::new(
                p(&format!("/comps/main/layers/clip{i}")),
                LayerContent::Footage(bae_render::FootageRef {
                    asset: p(&format!("/assets/clip{i}")),
                    name: format!("clip{i}"),
                    psd_layer: None,
                    file_revision: 0,
                    file: Some(path.clone()),
                    size: None,
                    alphabetical: false,
                    range: None,
                    source_time: rate.frame_to_time(frame),
                    sequence: None,
                    blend: None,
                    pass: None,
                    proxy_of: None,
                    color: Default::default(),
                }),
            ));
            // Each shows through the one above it, or it would not be read.
            comp.layers[i].opacity = 0.5;
        }
        comp
    };
    // The viewer, playback and the live preview, each at its own time.
    let mut renderers: Vec<Renderer> = (0..3).map(|_| Renderer::new(gpu.clone())).collect();
    for (k, r) in renderers.iter_mut().enumerate() {
        for frame in [k as i64 * 6, k as i64 * 6 + 1] {
            let frame = r
                .render_frame(&comp_at(frame), &RenderRequest::full())
                .unwrap();
            assert!(frame.warnings.is_empty(), "{:?}", frame.warnings);
        }
    }
    let library = renderers[0].media_library().clone();
    assert!(
        renderers
            .iter()
            .all(|r| Arc::ptr_eq(r.media_library(), &library))
    );
    // Frames 0, 6 and 12 are within a second: one decoder reads on through
    // them (one per renderer before, nine in all).
    for path in &paths {
        assert_eq!(library.decoder_count(path, &OpenOptions::default()), 1);
    }
}

#[cfg(feature = "media")]
#[test]
fn photoshop_masks_reach_the_frame_cache_and_gpu() {
    use bae_model::psd::{LayerImage, LayerKey, PixelMask};
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::new(gpu);
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../bae-interop-psd/tests/fixtures/art.psd");
    let comp_path = p("/comps/art");
    let mut comp = RenderComp::new(comp_path, 3, 2);
    let footage = |id, mask| {
        LayerContent::Footage(bae_render::FootageRef {
            asset: p("/assets/art"),
            name: "art".into(),
            file: Some(path.clone()),
            size: Some([3, 2]),
            source_time: Time::ZERO,
            sequence: None,
            alphabetical: false,
            range: None,
            file_revision: 0,
            psd_layer: Some(LayerImage {
                key: LayerKey::Id(id),
                canvas: false,
                mask,
            }),
            blend: None,
            pass: None,
            proxy_of: None,
            color: Default::default(),
        })
    };
    comp.layers.push(RenderLayer::new(
        p("/comps/art/base"),
        footage(2, PixelMask::Disabled),
    ));
    let raw = render(
        &mut renderer,
        &comp,
        &RenderRequest::full(),
        OutputAlpha::Straight,
    );
    assert!(raw.px(1, 0)[3].abs_diff(230) <= 1);
    comp.layers[0].content = footage(2, PixelMask::AsSaved);
    let masked = render(
        &mut renderer,
        &comp,
        &RenderRequest::full(),
        OutputAlpha::Straight,
    );
    assert_eq!(masked.px(0, 0)[3], 0);
    assert!(masked.px(1, 0)[3].abs_diff(115) <= 1);
    let mut group_mask = RenderLayer::new(
        p("/comps/art/group_mask"),
        footage(
            4,
            PixelMask::Group {
                origin: [1, 1],
                size: [3, 2],
                inverted: false,
                density: 65535,
            },
        ),
    );
    group_mask.blend_mode = BlendMode::StencilAlpha;
    comp.layers.insert(0, group_mask);
    let group = render(
        &mut renderer,
        &comp,
        &RenderRequest::full(),
        OutputAlpha::Straight,
    );
    assert_eq!(group.px(1, 1)[3], 0);
    assert!(group.px(1, 0)[3].abs_diff(115) <= 1);
}

#[cfg(feature = "media")]
#[test]
fn frame_mix_blends_neighbouring_sequence_frames() {
    let Some(gpu) = gpu() else { return };
    let dir = tempfile::tempdir().unwrap();
    // A 3-frame sequence: red, green, blue.
    for (i, rgb) in [[255u8, 0, 0], [0, 255, 0], [0, 0, 255]].iter().enumerate() {
        let data = [rgb[0], rgb[1], rgb[2], 255].repeat(4);
        bae_render::png_out::write_rgba8(
            &dir.path().join(format!("seq_{i:04}.png")),
            &bae_gpu::transfer::ImageData {
                width: 2,
                height: 2,
                format: bae_gpu::wgpu::TextureFormat::Rgba8Unorm,
                bytes_per_row: 8,
                data,
            },
        )
        .unwrap();
    }
    let fps = bae_model::FrameRate::FPS_30;
    let mut r = Renderer::new(gpu);
    let mut comp = RenderComp::new(p("/comps/main"), 2, 2);
    let footage = |blend| {
        LayerContent::Footage(bae_render::FootageRef {
            asset: p("/assets/seq"),
            name: "seq".into(),
            psd_layer: None,
            file_revision: 0,
            file: Some(dir.path().join("seq_0000.png")),
            size: None,
            alphabetical: false,
            range: None,
            source_time: fps.frame_to_time(1),
            sequence: Some(fps),
            blend,
            pass: None,
            proxy_of: None,
            color: Default::default(),
        })
    };
    comp.layers
        .push(RenderLayer::new(p("/comps/main/layers/seq"), footage(None)));
    let plain = render(&mut r, &comp, &RenderRequest::full(), OutputAlpha::Straight);
    assert_eq!(plain.px(0, 0), [0, 255, 0, 255]);
    comp.layers[0].content = footage(Some(bae_render::FrameBlend {
        span: fps.frame_duration(),
        pixel_motion: false,
    }));
    let frame = r.render_frame(&comp, &RenderRequest::full()).unwrap();
    assert!(frame.warnings.is_empty(), "{:?}", frame.warnings);
    let img = r.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
    let px = Image {
        w: img.width,
        data: img.data,
    }
    .px(1, 1);
    // ~5.5 % red + 89 % green + 5.5 % blue, still opaque.
    assert!(close(px, [14, 228, 14, 255], 4), "{px:?}");
}

#[test]
fn dissolve_frames_and_roi_use_composition_coordinates() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut comp = RenderComp::new(p("/comps/main"), 32, 24);
    comp.layers
        .push(solid("grain", [1., 1., 1., 0.5], [32, 24], [0., 0.]));
    for mode in [BlendMode::Dissolve, BlendMode::DancingDissolve] {
        comp.layers[0].blend_mode = mode;
        comp.time = Time::ZERO;
        let first = render(
            &mut r,
            &comp,
            &RenderRequest::full(),
            OutputAlpha::Premultiplied,
        );
        comp.time = comp.frame_rate.frame_to_time(1);
        let second = render(
            &mut r,
            &comp,
            &RenderRequest::full(),
            OutputAlpha::Premultiplied,
        );
        assert_eq!(first.data == second.data, mode == BlendMode::Dissolve);
        let req = RenderRequest {
            roi: Some(IRect::new(5, 7, 21, 18)),
            ..Default::default()
        };
        let crop = render(&mut r, &comp, &req, OutputAlpha::Premultiplied);
        for y in 0..11 {
            for x in 0..16 {
                let frame = u32::from(mode == BlendMode::DancingDissolve);
                let random =
                    blend_reference::random(x + 5, y + 7, comp.layers[0].path.as_str(), frame);
                assert_eq!(crop.px(x, y), [if random < 0.5 { 255 } else { 0 }; 4]);
                assert_eq!(crop.px(x, y), second.px(x + 5, y + 7));
            }
        }
    }
}

#[test]
fn nested_dissolve_time_invalidates_only_dancing_frames() {
    let mut inner = RenderComp::new(p("/comps/pre"), 4, 4);
    inner.layers.push(solid("grain", [1.; 4], [4, 4], [0., 0.]));
    let mut outer = RenderComp::new(p("/comps/main"), 4, 4);
    outer.layers.push(RenderLayer::new(
        p("/comps/main/layers/pre"),
        LayerContent::None,
    ));
    for mode in [BlendMode::Dissolve, BlendMode::DancingDissolve] {
        inner.layers[0].blend_mode = mode;
        let mut hashes = vec![];
        for n in [0, 1, 0] {
            inner.time = inner.frame_rate.frame_to_time(n);
            outer.layers[0].content = LayerContent::Comp(Arc::new(inner.clone()));
            hashes.push(outer.content_hash());
        }
        assert_eq!(hashes[0] == hashes[1], mode == BlendMode::Dissolve);
        assert_eq!(hashes[0], hashes[2]);
    }
}

#[test]
fn empty_stencil_clears_layers_below_and_keeps_layers_above() {
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::new(gpu);
    let mut comp = RenderComp::new(p("/comps/main"), 8, 8);
    comp.layers = vec![
        solid("above", [1., 0., 0., 1.], [1, 1], [0., 0.]),
        solid("stencil", [1.; 4], [3, 3], [3., 3.]),
        solid("middle", [0., 1., 0., 1.], [4, 8], [0., 0.]),
        solid("bottom", [0., 0., 1., 1.], [8, 8], [0., 0.]),
    ];
    for mode in [BlendMode::StencilAlpha, BlendMode::StencilLuma] {
        comp.layers[1].blend_mode = mode;
        for (offset, opacity) in [(3., 1.), (3., 0.), (30., 1.)] {
            comp.layers[1].transform = DAffine2::from_translation(DVec2::splat(offset));
            comp.layers[1].opacity = opacity;
            let img = render(
                &mut renderer,
                &comp,
                &RenderRequest::full(),
                OutputAlpha::Premultiplied,
            );
            assert_eq!(img.px(0, 0), [255, 0, 0, 255]);
            assert_eq!(img.px(1, 2), [0; 4]);
            assert_eq!(img.px(7, 7), [0; 4]);
            if offset == 3. && opacity == 1. {
                assert_eq!(img.px(3, 3), [0, 255, 0, 255]);
                assert_eq!(img.px(4, 3), [0, 0, 255, 255]);
            } else {
                assert_eq!(img.px(3, 3), [0; 4]);
            }
        }
    }
}

/// Blend Colors Using 1.0 Gamma (AE 26.2, sRGB working space): 50 % white
/// over red blends in gamma 2.2, G = 0.5^(1 / 2.2) = 0.7297; with Linearize
/// Working Space the buffer numbers blend as they are (0.5).
#[test]
fn linear_blending_mixes_in_gamma_2_2() {
    use bae_color::{WorkingSpace, builtin};
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu.clone());
    let mut c = RenderComp::new(p("/comps/main"), 2, 2);
    c.layers = vec![
        solid("white", [1.; 4], [2, 2], [0., 0.]),
        solid("red", [1., 0., 0., 1.], [2, 2], [0., 0.]),
    ];
    c.layers[0].opacity = 0.5;
    let req = RenderRequest {
        depth: BitDepth::Float32,
        format: bae_render::WorkFormat::Rgba32Float,
        ..Default::default()
    };
    for (working, green) in [
        (
            WorkingSpace::managed(builtin::SRGB).blend_gamma_1(true),
            0.7297,
        ),
        (WorkingSpace::unmanaged().blend_gamma_1(true), 0.7297),
        (WorkingSpace::managed(builtin::SRGB).linearized(true), 0.5),
        (WorkingSpace::managed(builtin::SRGB), 0.5),
    ] {
        c.working_space = working;
        let image = r.render_frame(&c, &req).unwrap().image;
        let got = bae_render::testing::read_pixels(&gpu, &image).unwrap()[0];
        assert!(
            (got[0] - 1.).abs() < 1e-4 && (got[1] - green).abs() < 1e-4,
            "{got:?}"
        );
    }
}

#[test]
fn float_arithmetic_preserves_hdr_and_negative_values() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu.clone());
    for mode in [
        BlendMode::Divide,
        BlendMode::Subtract,
        BlendMode::LinearBurn,
        BlendMode::LinearLight,
        BlendMode::Multiply,
    ] {
        let mut c = RenderComp::new(p("/comps/main"), 2, 2);
        let b = [2., -0.25, 0.75, 1.];
        let s = [0.5, 0.25, 0., 1.];
        c.layers = vec![
            solid("src", s, [2, 2], [0., 0.]),
            solid("base", b, [2, 2], [0., 0.]),
        ];
        c.layers[0].blend_mode = mode;
        let req = RenderRequest {
            depth: BitDepth::Float32,
            format: bae_render::WorkFormat::Rgba32Float,
            ..Default::default()
        };
        let image = r.render_frame(&c, &req).unwrap().image;
        let got = bae_render::testing::read_pixels(&gpu, &image).unwrap()[0];
        let want = blend_reference::pixel(mode, s, 1., b, req.depth, 0.);
        for i in 0..4 {
            // (0.75 divided by next to nothing is 412317, where floats are 0.03 apart.)
            let near = (want[i].abs() * 1e-6).max(0.001);
            assert!(
                (got[i] - want[i]).abs() < near,
                "{mode}: {got:?} vs {want:?}"
            );
        }
    }
}

/// Viewer display colour management: a linear-light working space's 0.5 is
/// shown display-encoded (≈ 188 on an sRGB display); without a transform the
/// numbers are shown as they are. The pipeline compiles in the background
/// the first time, so the frame is unconverted until it is ready.
#[test]
fn viewers_apply_the_display_transform() {
    use bae_color::{ColorContext, WorkingSpace, builtin};
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::with_config(
        gpu.clone(),
        bae_render::RendererConfig {
            frame_cache_bytes: 0,
            ..Default::default()
        },
    );
    let mut comp = RenderComp::new(p("/comps/main"), 16, 16);
    comp.layers = vec![bae_render::RenderLayer::new(
        p("/comps/main/layers/grey"),
        bae_render::LayerContent::Solid {
            color: [0.5, 0.5, 0.5, 1.0],
            width: 16,
            height: 16,
        },
    )];
    let shown = |renderer: &mut Renderer| {
        let (_, target) = renderer
            .render_frame_output(
                &comp,
                &RenderRequest::full(),
                None,
                OutputAlpha::Premultiplied,
                None,
            )
            .unwrap();
        let pixels = bae_gpu::transfer::read_texture(&gpu, target.view().texture()).unwrap();
        let px: [u8; 4] = pixels.pixel(8, 8).try_into().unwrap();
        px
    };
    let raw = shown(&mut renderer);
    assert!((i32::from(raw[0]) - 128).abs() <= 1, "{raw:?}");
    let linear = ColorContext::new(WorkingSpace::managed(builtin::SRGB).linearized(true))
        .display_transform()
        .unwrap();
    renderer.set_display_transform(Some(&linear));
    let start = std::time::Instant::now();
    let mut px = shown(&mut renderer);
    while px == raw && start.elapsed().as_secs() < 10 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        px = shown(&mut renderer);
    }
    assert!(
        (i32::from(px[0]) - 188).abs() <= 2 && px[0] == px[2],
        "{px:?}"
    );
    renderer.set_display_transform(None);
    assert_eq!(shown(&mut renderer), raw);
}

/// Layer > Quality > Sampling against AE 26.2.1: an 8×4 step image (0 0 0 255
/// 255 0 0 0) at 1000 %; row 20 across the rising edge. Bilinear ramps
/// linearly; Bicubic is Keys' cubic with a = −0.75 (AE's values exactly).
#[cfg(feature = "media")]
#[test]
fn bicubic_sampling_matches_ae() {
    let Some(gpu) = gpu() else { return };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("step.png");
    let mut data = Vec::new();
    for _ in 0..4 {
        for v in [0u8, 0, 0, 255, 255, 0, 0, 0] {
            data.extend_from_slice(&[v, v, v, 255]);
        }
    }
    bae_render::png_out::write_rgba8(
        &path,
        &bae_gpu::transfer::ImageData {
            width: 8,
            height: 4,
            format: bae_gpu::wgpu::TextureFormat::Rgba8Unorm,
            bytes_per_row: 32,
            data,
        },
    )
    .unwrap();
    const AE_BILINEAR: [i32; 10] = [13, 38, 64, 89, 115, 140, 166, 191, 217, 242];
    const AE_BICUBIC: [i32; 10] = [10, 33, 58, 85, 113, 142, 170, 197, 222, 245];
    let mut r = Renderer::new(gpu);
    for (bicubic, ae) in [(false, AE_BILINEAR), (true, AE_BICUBIC)] {
        let mut comp = RenderComp::new(p("/comps/main"), 80, 40);
        comp.background = [0.0, 0.0, 0.0, 1.0];
        let mut l = RenderLayer::new(
            p("/comps/main/layers/img"),
            LayerContent::Footage(bae_render::FootageRef {
                asset: p("/assets/img"),
                name: "img".into(),
                psd_layer: None,
                file_revision: 0,
                file: Some(path.clone()),
                size: None,
                alphabetical: false,
                range: None,
                source_time: Time::ZERO,
                sequence: None,
                blend: None,
                pass: None,
                proxy_of: None,
                color: Default::default(),
            }),
        );
        l.transform = DAffine2::from_scale(DVec2::splat(10.0));
        l.bicubic = bicubic;
        comp.layers.push(l);
        let frame = r.render_frame(&comp, &RenderRequest::full()).unwrap();
        let img = r.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
        let img = Image {
            w: img.width,
            data: img.data,
        };
        let got: Vec<i32> = (25..35).map(|x| i32::from(img.px(x, 20)[0])).collect();
        for (g, a) in got.iter().zip(ae) {
            assert!(
                (g - a).abs() <= 2,
                "bicubic={bicubic}: {got:?} vs AE {ae:?}"
            );
        }
    }
}

/// AE draws colour bars at the item's size for footage whose file is
/// missing; BAE draws them too for a file it cannot read (#869), never
/// nothing, and says why.
#[test]
fn missing_and_unreadable_footage_draws_colour_bars() {
    let Some(gpu) = gpu() else { return };
    let dir = tempfile::tempdir().unwrap();
    let unreadable = dir.path().join("clip.mov");
    std::fs::write(&unreadable, b"not a movie").unwrap();
    let size = [70, 36];
    let bars = bae_render::bars::color_bars(size, None);
    for file in [None, Some(unreadable)] {
        let mut r = Renderer::new(gpu.clone());
        let mut comp = RenderComp::new(p("/comps/main"), 80, 40);
        comp.layers.push(RenderLayer::new(
            p("/comps/main/layers/clip"),
            LayerContent::Footage(bae_render::FootageRef {
                asset: p("/assets/clip"),
                name: "clip.mov".into(),
                psd_layer: None,
                file_revision: 0,
                file: file.clone(),
                size: Some(size),
                alphabetical: false,
                range: None,
                source_time: Time::ZERO,
                sequence: None,
                blend: None,
                pass: None,
                proxy_of: None,
                color: Default::default(),
            }),
        ));
        let frame = r.render_frame(&comp, &RenderRequest::full()).unwrap();
        assert!(
            frame.warnings.iter().any(|w| w.contains("colour bars")),
            "{file:?}: {:?}",
            frame.warnings
        );
        let img = render(&mut r, &comp, &RenderRequest::full(), OutputAlpha::Straight);
        for (x, y) in [(3, 3), (15, 10), (69, 20), (5, 26), (30, 30), (66, 33)] {
            let [r, g, b, a] = bars[(y * size[0] + x) as usize];
            assert!(
                close(img.px(x, y), [r, g, b, a], 1),
                "{file:?} at {x},{y}: {:?} not {:?}",
                img.px(x, y),
                [r, g, b, a]
            );
        }
        // The item's size, not the comp's.
        assert_eq!(img.px(75, 10)[3], 0);
        assert_eq!(img.px(10, 38)[3], 0);
    }
}

/// The GPU works the bars out: each pixel is the one of `color_bars`, whatever part of them
/// shows, with the item's name over them. Nothing as large as the item is kept.
#[test]
fn colour_bars_are_worked_out_for_what_shows() {
    use bae_render::bars::{ColorBars, Label, color_bars};
    use bae_render::{CustomContent, LayerSource, RenderError, SourceProvider, WorkFormat};
    let Some(gpu) = gpu() else { return };
    struct Named([u32; 2], Label);
    impl SourceProvider for Named {
        fn id(&self) -> &str {
            "test.bars"
        }
        fn source(&self, _: &CustomContent) -> Result<Arc<dyn LayerSource>, RenderError> {
            Ok(Arc::new(ColorBars::new(self.0, Some(self.1.clone()))))
        }
    }
    let name = Label {
        size: [37, 21],
        coverage: (0..37 * 21).map(|i| (i * 7 % 256) as u8).collect(),
    };
    let shown = [160, 90];
    for size in [[640, 360], [1921, 1083], [161, 97], [5000, 2813]] {
        let bars = color_bars(size, Some(&name));
        let mut r = Renderer::new(gpu.clone());
        let provider = Named(size, name.clone());
        r.providers_mut().register(Arc::new(provider));
        let far = [size[0] - shown[0], size[1] - shown[1]];
        for (depth, format) in [
            (BitDepth::Bpc8, WorkFormat::Rgba16Float),
            (BitDepth::Float32, WorkFormat::Rgba32Float),
        ] {
            for from in [[0, 0], [far[0] / 2, far[1] * 3 / 4], far] {
                let mut comp = RenderComp::new(p("/comps/main"), shown[0], shown[1]);
                let content = CustomContent {
                    provider: "test.bars".into(),
                    prim: p("/assets/clip"),
                    size: Some(size),
                    hash: 1,
                    data: Arc::new(()),
                };
                let layer = p("/comps/main/layers/clip");
                let mut layer = RenderLayer::new(layer, LayerContent::Custom(content));
                layer.transform = DAffine2::from_translation(-DVec2::from(from.map(f64::from)));
                comp.layers.push(layer);
                let request = RenderRequest {
                    depth,
                    format,
                    ..RenderRequest::full()
                };
                let img = render(&mut r, &comp, &request, OutputAlpha::Straight);
                for y in 0..shown[1] {
                    for x in 0..shown[0] {
                        let of = bars[((y + from[1]) * size[0] + x + from[0]) as usize];
                        assert_eq!(
                            img.px(x, y),
                            of,
                            "{size:?} {depth:?} from {from:?}: {x}, {y}"
                        );
                    }
                }
            }
        }
        // (Any source of up to 2048 × 2048 is drawn whole.)
        let bytes = r.pool_stats().bytes;
        let large = size[0] * size[1] > 2048 * 2048;
        assert!(!large || bytes < 16 << 20, "{size:?}: {bytes} bytes");
    }
}

#[test]
fn rectangular_preview_cells_preserve_the_origin_and_partial_edge_coverage() {
    let Some(gpu) = gpu() else { return };
    let mut renderer = Renderer::new(gpu.clone());
    let mut comp = RenderComp::new(p("/comps/main"), 11, 13);
    comp.layers
        .push(solid("red", [1., 0., 0., 1.], [11, 13], [0., 0.]));
    for (region, steps) in [
        (IRect::from_size(11, 13), [2, 3]),
        (IRect::from_size(11, 13), [3, 2]),
        (IRect::new(5, 4, 11, 13), [3, 2]),
        (IRect::from_size(11, 13), [1, 99]),
        (IRect::from_size(11, 13), [99, 1]),
    ] {
        let grid = bae_render::DisplayGrid::new(region, steps);
        let frame = renderer
            .render_frame(
                &comp,
                &RenderRequest {
                    resolution: Resolution::Custom(steps[0].min(steps[1])),
                    roi: Some(grid.rect()),
                    ..RenderRequest::full()
                },
            )
            .unwrap();
        let target = renderer.output_texture_on_grid(
            &frame,
            OutputAlpha::Premultiplied,
            Default::default(),
            Some(grid),
            None,
        );
        let rect = target.rect();
        let [sx, sy] = steps.map(|s| s as i32);
        assert_eq!(
            (rect.x0, rect.y0),
            (region.x0 / sx * sx, region.y0 / sy * sy)
        );
        let data = bae_gpu::transfer::read_texture(&gpu, target.view().texture()).unwrap();
        assert_eq!(
            target.size(),
            [rect.width() / steps[0], rect.height() / steps[1]]
        );
        for y in 0..data.height {
            for x in 0..data.width {
                let px = rect.x0 + x as i32 * sx;
                let py = rect.y0 + y as i32 * sy;
                let area = (11 - px).clamp(0, sx) * (13 - py).clamp(0, sy);
                let alpha = (255. * f64::from(area) / f64::from(sx * sy)).round() as u8;
                let i = (y * data.bytes_per_row + x * 4) as usize;
                let got = data.data[i..i + 4].try_into().unwrap();
                assert!(
                    close(got, [alpha, 0, 0, alpha], 1),
                    "{region:?} {steps:?} ({x},{y}) {got:?}"
                );
            }
        }
    }
}

#[test]
fn every_custom_resolution_covers_partial_cells_on_the_same_canvas() {
    for sx in 1..=99i32 {
        for sy in 1..=99i32 {
            for region in [IRect::from_size(641, 359), IRect::new(17, 23, 517, 249)] {
                let rect = bae_render::DisplayGrid::new(region, [sx as u32, sy as u32]).rect();
                for (lo, hi, start, end, step) in [
                    (rect.x0, rect.x1, region.x0, region.x1, sx),
                    (rect.y0, rect.y1, region.y0, region.y1, sy),
                ] {
                    assert_eq!(lo % step, 0);
                    assert_eq!(hi % step, 0);
                    assert!((0..step).contains(&(start - lo)));
                    assert!((0..step).contains(&(hi - end)));
                }
            }
        }
    }
}

/// Preferences ▸ Video ▸ Enable HDR Previews: a viewer's output in the
/// display's extended range is a float target that keeps a 32-bpc
/// super-white above 1 (an 8-bit target holds white).
#[test]
fn extended_output_keeps_super_whites() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu.clone());
    let mut comp = RenderComp::new(p("/comps/main"), 4, 4);
    // 0.8 + 0.8 in float: 1.6.
    let mut top = solid("top", [0.8, 0.8, 0.8, 1.0], [4, 4], [0.0, 0.0]);
    top.blend_mode = BlendMode::Add;
    comp.layers.push(top);
    comp.layers
        .push(solid("bottom", [0.8, 0.8, 0.8, 1.0], [4, 4], [0.0, 0.0]));
    let request = RenderRequest {
        depth: BitDepth::Float32,
        ..RenderRequest::full()
    };
    let output = |r: &mut Renderer| {
        let (_, target) = r
            .render_frame_output(&comp, &request, None, OutputAlpha::Premultiplied, None)
            .unwrap();
        bae_gpu::transfer::read_texture(&gpu, target.view().texture()).unwrap()
    };
    let sdr = output(&mut r);
    assert_eq!(sdr.format, bae_gpu::wgpu::TextureFormat::Rgba8Unorm);
    assert_eq!(sdr.pixel(1, 1)[0], 255);
    r.set_extended_output(true);
    let hdr = output(&mut r);
    assert_eq!(hdr.format, bae_gpu::wgpu::TextureFormat::Rgba16Float);
    let px = hdr.pixel(1, 1);
    let red = half_to_f32(u16::from_le_bytes([px[0], px[1]]));
    assert!((red - 1.6).abs() < 0.01, "{red}");
}

/// IEEE half to f32 (normal numbers and zero).
fn half_to_f32(bits: u16) -> f32 {
    let exp = i32::from((bits >> 10) & 0x1f);
    let mantissa = f32::from(bits & 0x3ff) / 1024.0;
    let value = if exp == 0 {
        mantissa * 2f32.powi(-14)
    } else {
        (1.0 + mantissa) * 2f32.powi(exp - 15)
    };
    if bits & 0x8000 != 0 { -value } else { value }
}

/// A collapsed pre-comp's image covers what its layers draw, not all the comp
/// shows of its surroundings: turned at 10 % of its size that was 22,000
/// pixels wide (Direct3D 12 allows 16,384), and at 40 % 700 MB in a 4K comp.
#[test]
fn collapsed_precomps_take_the_memory_of_what_they_draw() {
    let Some(gpu) = gpu() else { return };
    let mut sub = RenderComp::new(p("/comps/sub"), 960, 540);
    let (red, blue) = ([1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]);
    // One inside its size, one far outside it.
    sub.layers
        .push(solid("red", red, [200, 200], [380.0, 170.0]));
    sub.layers
        .push(solid("blue", blue, [200, 200], [2380.0, 170.0]));
    let sub = Arc::new(sub);
    // Around the middle of the pre-comp, which stays in the comp's.
    let (middle, center) = (DVec2::new(480.0, 270.0), DVec2::new(960.0, 540.0));
    for (scale, degrees) in [(0.1, 30.0f64), (0.4, 45.0), (1.0, 90.0)] {
        let turn = DAffine2::from_scale_angle_translation(
            DVec2::splat(scale),
            degrees.to_radians(),
            center,
        ) * DAffine2::from_translation(-middle);
        for masked in [false, true] {
            let mut r = Renderer::new(gpu.clone());
            let mut comp = RenderComp::new(p("/comps/main"), 1920, 1080);
            let mut pre =
                RenderLayer::new(p("/comps/main/layers/pre"), LayerContent::Comp(sub.clone()));
            pre.transform = turn;
            pre.continuous = true;
            if masked {
                // Around the red one only.
                let shape = bae_model::BezierPath {
                    closed: true,
                    vertices: vec![[300., 90.], [660., 90.], [660., 450.], [300., 450.]],
                    in_tangents: vec![[0.0; 2]; 4],
                    out_tangents: vec![[0.0; 2]; 4],
                    ..Default::default()
                };
                pre.masks.push(bae_render::RenderMask {
                    path: p("/comps/main/layers/pre/masks/m"),
                    shape,
                    mode: bae_render::MaskMode::Add,
                    inverted: false,
                    opacity: 1.0,
                    feather: [0.0, 0.0],
                    expansion: 0.0,
                    linear_falloff: false,
                    motion: Vec::new(),
                });
            }
            comp.layers.push(pre);
            comp.layers
                .push(solid("bg", [0.0, 1.0, 0.0, 1.0], [1920, 1080], [0.0, 0.0]));
            let img = render(&mut r, &comp, &RenderRequest::full(), OutputAlpha::Straight);
            let name = format!("{scale} at {degrees} degrees, masked {masked}");
            let at = |x: f64, y: f64| turn.transform_point2(DVec2::new(x, y));
            let green = [0, 255, 0, 255];
            let second = if masked { green } else { [0, 0, 255, 255] };
            for (point, want) in [
                (at(480.0, 270.0), [255, 0, 0, 255]),
                (at(395.0, 185.0), [255, 0, 0, 255]),
                (at(480.0, 100.0), green),
                (at(2480.0, 270.0), second),
                (at(2395.0, 355.0), second),
                (at(2300.0, 270.0), green),
                (at(1400.0, 270.0), green),
            ] {
                let [x, y] = point.floor().to_array();
                if (0.0..1920.0).contains(&x) && (0.0..1080.0).contains(&y) {
                    let got = img.px(x as u32, y as u32);
                    assert!(close(got, want, 1), "{name} ({x}, {y}): {got:?}, {want:?}");
                }
            }
            // The two layers and what lies between them, the comp itself and
            // the picture read back.
            let mib = r.pool_stats().bytes >> 20;
            assert!(mib < 80, "{name}: {mib} MiB");
        }
    }
}

/// A 2D pre-comp with Collapse Transformations on has no frame: a layer of it
/// outside its size still shows, also under a track matte (AE 26.2.1: a
/// 160 × 160 pre-comp with an 80 × 80 solid at x 200..280 inside it).
#[test]
fn collapsed_2d_precomps_show_what_lies_outside_them() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut sub = RenderComp::new(p("/comps/sub"), 160, 160);
    sub.layers.push(RenderLayer {
        path: p("/comps/sub/layers/dot"),
        ..solid("dot", [1.0, 0.3, 0.1, 1.0], [80, 80], [200.0, 40.0])
    });
    let sub = Arc::new(sub);
    let comp = |collapse: bool, matte: bool| {
        let mut comp = RenderComp::new(p("/comps/main"), 640, 360);
        let mut pre =
            RenderLayer::new(p("/comps/main/layers/pre"), LayerContent::Comp(sub.clone()));
        pre.transform = DAffine2::from_translation(DVec2::new(240.0, 100.0));
        pre.continuous = collapse;
        if matte {
            let mut window = solid("window", [1.0, 1.0, 1.0, 1.0], [600, 300], [20.0, 30.0]);
            window.visible = false;
            comp.layers.push(window);
            pre.track_matte = Some(TrackMatte {
                layer: 0,
                mode: TrackMatteMode::Luma,
            });
        }
        comp.layers.push(pre);
        comp.layers
            .push(solid("bg", [0.06, 0.1, 0.18, 1.0], [640, 360], [0.0, 0.0]));
        comp
    };
    let (bg, dot) = ([15, 26, 46, 255], [255, 77, 26, 255]);
    for (name, collapse, matte, shown) in [
        ("Flat", false, false, false),
        ("Collapsed", true, false, true),
        ("CollapsedLuma", true, true, true),
    ] {
        let img = render(
            &mut r,
            &comp(collapse, matte),
            &RenderRequest::full(),
            OutputAlpha::Straight,
        );
        // AE draws the solid at 440..520 × 140..220.
        let inside = if shown { dot } else { bg };
        for (x, y, want) in [
            (440, 140, inside),
            (519, 219, inside),
            (480, 180, inside),
            (439, 180, bg),
            (520, 180, bg),
        ] {
            assert!(
                close(img.px(x, y), want, 1),
                "{name} ({x}, {y}): {:?}, AE {want:?}",
                img.px(x, y)
            );
        }
    }
}

/// What lies under a layer that fills the picture with opaque pixels is not
/// drawn, and the picture is the same to the last bit: covers of every kind at
/// random places and resolutions, against the same one with an effect nobody
/// knows, which covers nothing.
#[cfg(feature = "media")]
#[test]
fn leaving_out_covered_layers_changes_no_pixel() {
    let Some(gpu) = gpu() else { return };
    let dir = tempfile::tempdir().unwrap();
    let footage = |[width, height]: [u32; 2]| {
        let path = dir.path().join(format!("{width}.jpg"));
        let picture = image::RgbImage::from_fn(width, height, |x, y| {
            image::Rgb([(x * 7) as u8, (y * 11) as u8, ((x ^ y) * 5) as u8])
        });
        picture.save(&path).unwrap();
        LayerContent::Footage(bae_render::FootageRef {
            asset: p(&format!("/assets/a{width}")),
            range: None,
            pass: None,
            name: "img".into(),
            psd_layer: None,
            file_revision: 0,
            file: Some(path),
            size: None,
            alphabetical: false,
            source_time: Time::ZERO,
            sequence: None,
            blend: None,
            proxy_of: None,
            color: Default::default(),
        })
    };
    let sizes = [[64, 36], [128, 72], [32, 18], [61, 47]];
    let files = sizes.map(footage);
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut random = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 20) % n
    };
    let effect = |name: &str| bae_render::RenderEffect {
        path: p("/comps/main/layers/x/effects/e"),
        effect: name.into(),
        enabled: true,
        params: Vec::new(),
    };
    let mut r = Renderer::new(gpu.clone());
    let mut left_out = [0; 3];
    for case in 0..400 {
        let kind = random(3) as usize;
        let which = random(4) as usize;
        let size @ [w, h] = sizes[which];
        let colour = [0.2, 0.7, 0.4, 1.0];
        let mut cover = solid("cover", colour, size, [0., 0.]);
        match kind {
            0 => {}
            1 => cover.content = files[which].clone(),
            _ => {
                let mut inner = RenderComp::new(p("/comps/inner"), w, h);
                inner.layers = vec![
                    solid("a", colour, size, [0., 0.]),
                    solid("b", [1.; 4], [9, 9], [3., 3.]),
                ];
                cover.content = LayerContent::Comp(Arc::new(inner));
            }
        }
        // Around the size that just fills the frame.
        let fit = [64. / f64::from(w), 36. / f64::from(h)];
        let scale = [0, 1].map(|axis| match random(4) {
            0 => fit[axis],
            1 => fit[axis].max(1.),
            _ => fit[axis] * (0.98 + random(8) as f64 * 0.02),
        });
        let at = [0, 1].map(|axis| {
            let over = [64., 36.][axis] - f64::from(size[axis]) * scale[axis];
            over * [0., 0.5, 1., 0.3][random(4) as usize]
        });
        cover.transform =
            DAffine2::from_translation(DVec2::from(at)) * DAffine2::from_scale(DVec2::from(scale));
        let mut below = solid("below", [3., 0.1, 0.5, 0.8], [40, 60], [20., -9.]);
        below.effects = vec![effect("Unknown")];
        let above = solid("above", [0.3, 0.1, 0.9, 0.5], [30, 13], [8.3, 4.]);
        let mut comp = RenderComp::new(p("/comps/main"), 64, 36);
        comp.layers = vec![
            above,
            cover,
            below,
            solid("floor", [1.; 4], [50, 30], [2., 2.]),
        ];
        let float = random(2) == 1;
        let request = RenderRequest {
            resolution: [
                Resolution::Full,
                Resolution::Half,
                Resolution::Custom(3),
                Resolution::Quarter,
            ][random(4) as usize],
            roi: (random(3) == 0).then(|| IRect::new(5, 3, 60, 30)),
            depth: [BitDepth::Bpc8, BitDepth::Float32][usize::from(float)],
            format: [
                bae_render::WorkFormat::Rgba16Float,
                bae_render::WorkFormat::Rgba32Float,
            ][usize::from(float)],
            ..Default::default()
        };
        let mut draw = |comp: &RenderComp| {
            let frame = r.render_frame(comp, &request).unwrap();
            let pixels = bae_render::testing::read_pixels(&gpu, &frame.image).unwrap();
            // (The layer below says that nobody knows its effect.)
            (pixels, frame.warnings.is_empty())
        };
        let (pixels, covered) = draw(&comp);
        comp.layers[1].effects = vec![effect("CINEMA 4D Effect")];
        let (whole, nothing_left_out) = draw(&comp);
        assert!(!nothing_left_out);
        let off = pixels.iter().zip(&whole).position(|(a, b)| a != b);
        assert!(
            off.is_none(),
            "case {case}, kind {kind}: {size:?} {scale:?} {at:?} {request:?}: {off:?} {:?} {:?}",
            pixels[off.unwrap()],
            whole[off.unwrap()],
        );
        left_out[kind] += usize::from(covered);
    }
    assert!(left_out.iter().all(|&n| n > 20), "{left_out:?}");
}
