//! Still pictures stay on the GPU as small as they can be kept
//! (`bae_media::FrameRequest::compact`): with four bytes for a pixel of 8 bits per
//! channel, and without what is transparent around them. What is drawn of them
//! is what was drawn when all of them were there as half floats.
#![cfg(feature = "media")]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_anim::LayerQuality;
use bae_media::export::{EncodeSettings, VideoCodec};
use bae_media::{AlphaMode, ColorInfo, CpuFrame, PixelAspect, PixelFormat};
use bae_model::{BezierPath, EffectDef, FrameRate, PrimPath, Time};
use bae_render::testing::{read_pixels, with_pictures_kept_whole};
use bae_render::{
    BitDepth, BlendMode, Effect, EffectParams, EncodeContext, FootageRef, GpuImage, IRect,
    ImageAlpha, LayerContent, MaskMode, RenderComp, RenderEffect, RenderError, RenderLayer,
    RenderMask, RenderPurpose, RenderRequest, Renderer, RendererConfig, Resolution,
};
use glam::{DAffine2, DMat4, DVec2, DVec3};

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

const PICTURE: [u32; 2] = [600, 400];

/// How transparent a picture is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Alpha {
    Soft,
    Hard,
    Opaque,
    /// Soft, and as far as three sides of the picture.
    Cropped,
}

/// Straight colour at a pixel: a mottled spot away from the edges.
fn colour(kind: Alpha, x: u32, y: u32) -> [f32; 4] {
    let centre = if kind == Alpha::Cropped {
        [90.0, 200.0]
    } else {
        [330.0, 170.0]
    };
    let radius = if kind == Alpha::Cropped {
        [180.0, 230.0]
    } else {
        [140.0, 90.0]
    };
    let at = [
        f64::from(x) + 0.5 - centre[0],
        f64::from(y) + 0.5 - centre[1],
    ];
    let far = (at[0] / radius[0]).hypot(at[1] / radius[1]);
    let alpha = match kind {
        Alpha::Opaque => 1.0,
        Alpha::Hard => f64::from(u8::from(far < 1.0 && !(x / 9 + y / 7).is_multiple_of(5))),
        _ => ((1.0 - far) * 3.0).clamp(0.0, 1.0),
    };
    let noise =
        |k: u32| (x.wrapping_mul(7919) ^ y.wrapping_mul(104729) ^ k).wrapping_mul(2654435761) >> 24;
    let c = [1, 2, 3].map(|k| (f64::from(noise(k)) * 0.4 + f64::from((x * k + y) % 153)) / 255.0);
    [c[0] as f32, c[1] as f32, c[2] as f32, alpha as f32]
}

fn write(dir: &Path, kind: Alpha, bits: u8) -> PathBuf {
    let path = dir.join(format!("{kind:?}{bits}.png"));
    let [w, h] = PICTURE;
    let mut settings = EncodeSettings::new(&path, VideoCodec::Png, w, h, FrameRate::FPS_30);
    settings.bit_depth = bits;
    settings.alpha = if kind == Alpha::Opaque {
        AlphaMode::Opaque
    } else {
        AlphaMode::Straight
    };
    let samples = (0..h).flat_map(|y| (0..w).flat_map(move |x| colour(kind, x, y)));
    let frame = CpuFrame {
        width: w,
        height: h,
        format: PixelFormat::Rgba32Float,
        data: samples.flat_map(f32::to_ne_bytes).collect(),
        alpha: settings.alpha,
        color: ColorInfo::srgb(),
        pixel_aspect: PixelAspect::SQUARE,
    };
    bae_media::export::write_image_file(&settings, &path, &frame).unwrap();
    path
}

fn footage(file: &Path, working: &bae_color::WorkingSpace) -> LayerContent {
    LayerContent::Footage(FootageRef {
        asset: p("/assets/picture"),
        name: "picture".into(),
        psd_layer: None,
        file_revision: 0,
        file: Some(file.to_owned()),
        size: None,
        alphabetical: false,
        range: None,
        source_time: Time::ZERO,
        sequence: None,
        blend: None,
        pass: None,
        proxy_of: None,
        color: Arc::new(bae_render::FootageColor {
            working: working.clone(),
            ..Default::default()
        }),
    })
}

fn mask() -> RenderMask {
    RenderMask {
        path: p("/comps/main/layers/l/masks/m"),
        shape: BezierPath {
            vertices: vec![[250.0, 60.0], [470.0, 150.0], [300.0, 280.0]],
            in_tangents: vec![[0.0; 2]; 3],
            out_tangents: vec![[0.0; 2]; 3],
            closed: true,
            feather: Vec::new(),
        },
        mode: MaskMode::Add,
        inverted: false,
        opacity: 0.8,
        feather: [9.0, 9.0],
        expansion: 0.0,
        linear_falloff: false,
        motion: Vec::new(),
    }
}

type Change = fn(&mut RenderLayer);

fn placed(l: &mut RenderLayer, scale: f64, turned: f64, at: [f64; 2]) {
    let centre = DVec2::new(330.0, 170.0);
    l.transform =
        DAffine2::from_scale_angle_translation(DVec2::splat(scale), turned, DVec2::from(at))
            * DAffine2::from_translation(-centre);
}

/// Where the layer is and how it is drawn; whether its pixels lie on the comp's.
const WAYS: [(&str, bool, Change); 16] = [
    ("as it is", true, |_| {}),
    ("moved by whole pixels", true, |l| {
        placed(l, 1.0, 0.0, [200.0, 140.0])
    }),
    ("see-through", true, |l| l.opacity = 0.37),
    ("multiplied", true, |l| l.blend_mode = BlendMode::Multiply),
    ("a stencil", true, |l| {
        l.blend_mode = BlendMode::StencilAlpha
    }),
    ("masked", true, |l| l.masks = vec![mask()]),
    ("a draft", true, |l| {
        placed(l, 0.41, 0.3, [240.0, 135.0]);
        l.quality = LayerQuality::Draft;
    }),
    ("an outline", true, |l| l.quality = LayerQuality::Wireframe),
    ("half", false, |l| placed(l, 0.5, 0.0, [240.0, 135.0])),
    ("smaller", false, |l| placed(l, 0.37, 0.0, [240.3, 135.8])),
    ("turned", false, |l| placed(l, 0.9, 0.4, [240.3, 135.8])),
    ("larger", false, |l| placed(l, 2.3, 0.2, [240.3, 135.8])),
    ("larger, bicubic", false, |l| {
        placed(l, 2.3, 0.2, [240.3, 135.8]);
        l.bicubic = true;
    }),
    ("tiny", false, |l| placed(l, 0.011, 0.0, [240.3, 135.8])),
    ("masked and turned", false, |l| {
        placed(l, 0.9, 0.4, [240.3, 135.8]);
        l.masks = vec![mask()];
    }),
    ("in space", false, |l| {
        l.matrix_3d = Some(
            DMat4::from_translation(DVec3::new(240.0, 135.0, 60.0))
                * DMat4::from_rotation_y(0.7)
                * DMat4::from_translation(DVec3::new(-330.0, -170.0, 0.0)),
        );
    }),
];

fn comp(file: &Path, working: &bae_color::WorkingSpace, change: Change) -> RenderComp {
    let mut comp = RenderComp::new(p("/comps/main"), 480, 270);
    comp.working_space = working.clone();
    let mut layer = RenderLayer::new(p("/comps/main/layers/l"), footage(file, working));
    change(&mut layer);
    let below = RenderLayer::new(
        p("/comps/main/layers/below"),
        LayerContent::Solid {
            color: [0.7, 0.4, 0.2, 0.8],
            width: 480,
            height: 200,
        },
    );
    comp.layers = vec![layer, below];
    comp
}

/// Like an AE plug-in that takes the colours under transparent pixels, and shows them all.
struct Reveals(EffectDef);

impl Effect for Reveals {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn takes_hidden_colors(&self) -> bool {
        true
    }

    fn render(
        &self,
        _: &mut EncodeContext<'_>,
        _: &EffectParams<'_>,
        input: &GpuImage,
        _: IRect,
    ) -> Result<GpuImage, RenderError> {
        assert_eq!(input.alpha, ImageAlpha::Straight);
        let mut out = input.clone();
        out.alpha = ImageAlpha::Opaque;
        Ok(out)
    }
}

/// The picture of `comp` in a layer of its own, with that effect.
fn revealed(comp: &RenderComp, visible: bool) -> RenderLayer {
    let mut layer = RenderLayer::new(
        p("/comps/main/layers/revealed"),
        comp.layers[0].content.clone(),
    );
    layer.visible = visible;
    layer.effects = vec![RenderEffect {
        path: p("/comps/main/layers/revealed/effects/reveals"),
        effect: "test.reveals".into(),
        enabled: true,
        params: Vec::new(),
    }];
    layer
}

/// One that keeps nothing it has drawn.
fn renderer(gpu: &Arc<bae_gpu::GpuContext>) -> Renderer {
    let config = RendererConfig {
        frame_cache_bytes: 0,
        layer_cache: false,
        ..RendererConfig::default()
    };
    let mut renderer = Renderer::with_config(gpu.clone(), config);
    let def = EffectDef {
        match_name: "test.reveals".into(),
        name: "Reveals".into(),
        category: String::new(),
        plugin: None,
        params: Vec::new(),
        thread_safe: true,
        gpu: true,
    };
    renderer.effects_mut().register(Arc::new(Reveals(def)));
    renderer
}

/// As the render queue draws it: with the pipelines for the blend mode, which a preview
/// draws without until they are compiled.
fn last() -> RenderRequest {
    RenderRequest {
        purpose: RenderPurpose::Final,
        ..RenderRequest::full()
    }
}

fn pixels(renderer: &mut Renderer, comp: &RenderComp, request: &RenderRequest) -> Vec<[f32; 4]> {
    let frame = renderer.render_frame(comp, request).unwrap();
    assert!(frame.warnings.is_empty(), "{:?}", frame.warnings);
    read_pixels(renderer.gpu(), &frame.image).unwrap()
}

/// The largest difference in 1/255, and how many pixels are others in a file of 8
/// bits per channel.
fn compared(a: &[[f32; 4]], b: &[[f32; 4]]) -> (f32, usize) {
    assert_eq!(a.len(), b.len());
    let code = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round();
    let mut out = (0.0f32, 0);
    for (a, b) in a.iter().zip(b) {
        let off = a.iter().zip(b).map(|(a, b)| (a - b).abs());
        out.0 = off.fold(out.0, |most, off| most.max(off * 255.0));
        out.1 += usize::from(a.map(code) != b.map(code));
    }
    out
}

fn looks_the_same(kind: Alpha, bits: u8) {
    compare(kind, bits, false);
}

/// `beside`: with a layer of the same picture whose effect wants its hidden colours; all
/// draw with a picture that has them then, not multiplied with alpha.
fn compare(kind: Alpha, bits: u8, beside: bool) {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let plain = bae_color::WorkingSpace::unmanaged();
    let linear = bae_color::WorkingSpace::managed(bae_color::builtin::REC709).linearized(true);
    let depths = [BitDepth::Bpc8, BitDepth::Bpc16, BitDepth::Float32];
    let file = write(dir.path(), kind, bits);
    let (mut whole, mut kept) = (renderer(&gpu), renderer(&gpu));
    for (name, same, change) in WAYS {
        for (space, working) in [("plain", &plain), ("linear", &linear)] {
            for resolution in [Resolution::Full, Resolution::Half, Resolution::Quarter] {
                for depth in depths {
                    let request = RenderRequest {
                        depth,
                        resolution,
                        ..last()
                    };
                    let mut comp = comp(&file, working, change);
                    let before = with_pictures_kept_whole(|| pixels(&mut whole, &comp, &request));
                    if beside {
                        comp.layers.push(revealed(&comp, false));
                    }
                    let now = pixels(&mut kept, &comp, &request);
                    let what =
                        format!("{kind:?} {bits} {name}, {space}, {resolution:?}, {depth:?}");
                    assert!(before.iter().any(|p| *p != before[0]), "{what}: nothing");
                    let (most, codes) = compared(&before, &now);
                    // Pixel by pixel in half floats: the same bits. (Of whole floats
                    // the last ones can be others.)
                    let whole = same && resolution == Resolution::Full;
                    let exact = whole && depth != BitDepth::Float32;
                    // Between pixels a texture unit mixes them in steps of 1/256, and
                    // each make rounds in its own way. (The picture is a mottled one.)
                    let (most_off, codes_off) = match whole {
                        // (Multiplied later, and rounded once more: less than a level, which
                        // makes some the next one.)
                        _ if beside => (1.0, before.len()),
                        true if exact => (0.0, 0),
                        true => (0.001, 0),
                        false => (1.5, before.len() / 50),
                    };
                    assert!(
                        most <= most_off && codes <= codes_off,
                        "{what}: {most:.4}/255 off, {codes} pixels are others in 8 bits"
                    );
                }
            }
        }
    }
}

#[test]
fn soft_pictures_look_the_same() {
    looks_the_same(Alpha::Soft, 8);
}

#[test]
fn hard_pictures_look_the_same() {
    looks_the_same(Alpha::Hard, 8);
}

#[test]
fn opaque_pictures_look_the_same() {
    looks_the_same(Alpha::Opaque, 8);
}

#[test]
fn pictures_as_far_as_their_edges_look_the_same() {
    looks_the_same(Alpha::Cropped, 8);
}

#[test]
fn pictures_of_16_bits_look_the_same() {
    looks_the_same(Alpha::Soft, 16);
}

#[test]
fn pictures_beside_one_with_its_hidden_colours_look_the_same() {
    compare(Alpha::Soft, 8, true);
    compare(Alpha::Hard, 8, true);
}

/// A plug-in that takes them gets the colours a picture has under its transparent pixels
/// (AE 26.2.1), and other layers draw with the same picture: there are not two of it.
#[test]
fn what_a_picture_hides_reaches_an_effect_that_wants_it() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let file = write(dir.path(), Alpha::Soft, 8);
    let mut renderer = renderer(&gpu);
    let cache = Arc::new(bae_media::FrameCache::new(1 << 24));
    renderer.set_media_library(Arc::new(bae_media::MediaLibrary::new(
        bae_media::MediaFormats::builtin(),
        cache.clone(),
    )));
    let mut comp = comp(&file, &bae_color::WorkingSpace::unmanaged(), |_| {});
    let layer = revealed(&comp, true);
    comp.layers.insert(0, layer);
    let drawn = pixels(&mut renderer, &comp, &last());
    for (x, y) in [(5, 5), (330, 170), (470, 260)] {
        let [r, g, b, _] = colour(Alpha::Soft, x, y);
        let got = drawn[(y * 480 + x) as usize];
        for (got, want) in got.into_iter().zip([r, g, b, 1.0]) {
            assert!(
                (got - want).abs() < 1.5 / 255.0,
                "{x},{y}: {got} for {want}"
            );
        }
    }
    let [w, h] = PICTURE.map(u64::from);
    assert_eq!(cache.stats().bytes, w * h * 8);
}

/// A picture alone in a comp of its size: the comp hands it on as it is, to those that
/// can read it so.
#[test]
fn a_comp_that_shows_one_picture_hands_it_on() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let plain = bae_color::WorkingSpace::unmanaged();
    let linear = bae_color::WorkingSpace::managed(bae_color::builtin::REC709).linearized(true);
    let (mut whole, mut kept) = (renderer(&gpu), renderer(&gpu));
    for (kind, bits) in [(Alpha::Soft, 8), (Alpha::Opaque, 8), (Alpha::Soft, 16)] {
        let file = write(dir.path(), kind, bits);
        for (working, nested) in [(&plain, 0), (&plain, 1), (&linear, 0), (&linear, 1)] {
            for depth in [BitDepth::Bpc8, BitDepth::Float32] {
                let own = |name: &str, content| {
                    let mut comp = RenderComp::new(p(name), PICTURE[0], PICTURE[1]);
                    comp.working_space = working.clone();
                    let layer = RenderLayer::new(p(&format!("{name}/layers/l")), content);
                    comp.layers = vec![layer];
                    comp
                };
                let mut comp = own("/comps/inner", footage(&file, working));
                if nested > 0 {
                    comp = own("/comps/main", LayerContent::Comp(Arc::new(comp)));
                    let mut again = comp.layers[0].clone();
                    again.path = p("/comps/main/layers/again");
                    again.transform = DAffine2::from_translation(DVec2::new(90.0, 40.0));
                    comp.layers.push(again);
                }
                let request = RenderRequest { depth, ..last() };
                let before = with_pictures_kept_whole(|| pixels(&mut whole, &comp, &request));
                let now = pixels(&mut kept, &comp, &request);
                let (most, codes) = compared(&before, &now);
                let what = format!("{kind:?} {bits}, in {nested} comps, {depth:?}");
                assert!(
                    most <= 0.001 && codes == 0,
                    "{what}: {most}, {codes} others"
                );
            }
        }
    }
}

/// A proxy half as large as its item is drawn as large as that, also where its colours are
/// converted into a texture that is larger than the picture.
#[test]
fn a_proxy_is_as_large_as_its_item() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let file = write(dir.path(), Alpha::Opaque, 8);
    let linear = bae_color::WorkingSpace::managed(bae_color::builtin::REC709).linearized(true);
    for working in [bae_color::WorkingSpace::unmanaged(), linear] {
        let LayerContent::Footage(mut proxy) = footage(&file, &working) else {
            unreachable!()
        };
        proxy.size = Some(PICTURE.map(|v| v * 2));
        proxy.proxy_of = Some(proxy.asset.clone());
        let mut comp = RenderComp::new(p("/comps/main"), PICTURE[0] * 2, PICTURE[1] * 2);
        comp.working_space = working;
        let layer = p("/comps/main/layers/l");
        comp.layers = vec![RenderLayer::new(layer, LayerContent::Footage(proxy))];
        let now = pixels(&mut renderer(&gpu), &comp, &last());
        // (Its edges are soft.)
        let [w, h] = [comp.width as usize, comp.height as usize];
        let inside = |i: usize| (2..w - 2).contains(&(i % w)) && (2..h - 2).contains(&(i / w));
        let mut inside = now.iter().enumerate().filter(|(i, _)| inside(*i));
        assert!(inside.all(|(_, p)| p[3] == 1.0), "{:?}", comp.working_space);
    }
}

#[test]
fn a_picture_takes_the_memory_it_needs() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let plain = bae_color::WorkingSpace::unmanaged();
    let pixels_of = |w: u64, h: u64| w * h;
    let all = pixels_of(600, 400);
    // What shows of the spot, and a pixel around it.
    let spot = pixels_of(282, 182);
    for (kind, bits, bytes) in [
        (Alpha::Opaque, 8, all * 4),
        (Alpha::Opaque, 16, all * 8),
        (Alpha::Soft, 8, spot * 4),
        (Alpha::Hard, 8, spot * 4),
        (Alpha::Soft, 16, spot * 8),
    ] {
        let file = write(dir.path(), kind, bits);
        let mut renderer = renderer(&gpu);
        let cache = Arc::new(bae_media::FrameCache::new(1 << 24));
        renderer.set_media_library(Arc::new(bae_media::MediaLibrary::new(
            bae_media::MediaFormats::builtin(),
            cache.clone(),
        )));
        let comp = comp(&file, &plain, |_| {});
        pixels(&mut renderer, &comp, &RenderRequest::full());
        let took = cache.stats().bytes;
        assert!(
            took <= bytes && took * 10 >= bytes * 9,
            "{kind:?} {bits}: {took} of {bytes}"
        );
    }
}

/// `cargo test -p bae-render --release --test kept_pictures -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn what_a_frame_of_large_pictures_takes() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let plain = bae_color::WorkingSpace::unmanaged();
    // `BAE_PICTURES=46`: that many layers, each of a file of its own.
    let layers = std::env::var("BAE_PICTURES").ok();
    let layers: usize = layers.and_then(|n| n.parse().ok()).unwrap_or(24);
    let write = |name: &str, i: usize, alpha: fn(f64, f64) -> u8| {
        let path = dir.path().join(format!("{name}{i}.png"));
        let (w, h) = (3840u32, 2160u32);
        let mut settings = EncodeSettings::new(&path, VideoCodec::Png, w, h, FrameRate::FPS_30);
        settings.bit_depth = 8;
        settings.alpha = AlphaMode::Straight;
        settings.png_compression = bae_media::export::PngCompression::Fast;
        let data = (0..h).flat_map(|y| {
            (0..w).flat_map(move |x| {
                let a = alpha(f64::from(x) / f64::from(w), f64::from(y) / f64::from(h));
                [
                    (x / 8) as u8,
                    (y / 8) as u8,
                    ((x + y) / 16 + i as u32) as u8,
                    a,
                ]
            })
        });
        let frame = CpuFrame {
            width: w,
            height: h,
            format: PixelFormat::Rgba8,
            data: data.collect(),
            alpha: settings.alpha,
            color: ColorInfo::srgb(),
            pixel_aspect: PixelAspect::SQUARE,
        };
        bae_media::export::write_image_file(&settings, &path, &frame).unwrap();
        path
    };
    let spot = |x: f64, y: f64| {
        let far = ((x - 0.5) / 0.27).hypot((y - 0.5) / 0.27);
        (((1.0 - far) * 9.0).clamp(0.0, 1.0) * 255.0) as u8
    };
    type Look = (&'static str, fn(f64, f64) -> u8);
    let sets: [Look; 3] = [
        ("opaque", |_, _| 255),
        ("a third shows", spot),
        ("veil", |x, y| (60.0 + 100.0 * x * y) as u8),
    ];
    for (name, alpha) in sets {
        // (Four files, so that writing them does not take long; each layer keeps its own.)
        let files: Vec<_> = (0..4).map(|i| write(name, i, alpha)).collect();
        let files: Vec<PathBuf> = (0..layers)
            .map(|i| {
                let copy = dir.path().join(format!("{name}-{i}.png"));
                std::fs::hard_link(&files[i % 4], &copy).unwrap();
                copy
            })
            .collect();
        for (way, scale) in [("full size", 1.0), ("between", 1.0), ("a quarter", 0.23)] {
            for whole in [true, false] {
                let mut renderer = renderer(&gpu);
                // (Room for all of them.)
                renderer.set_media_library(Arc::new(bae_media::MediaLibrary::new(
                    bae_media::MediaFormats::builtin(),
                    Arc::new(bae_media::FrameCache::new(4 << 30)),
                )));
                let at = |time: usize| {
                    let mut comp = RenderComp::new(p("/comps/main"), 3840, 2160);
                    comp.layers = (files.iter().enumerate())
                        .map(|(i, file)| {
                            let path = p(&format!("/comps/main/layers/l{i}"));
                            let mut layer = RenderLayer::new(path, footage(file, &plain));
                            let by = (time * 2 + i * 20) as f64;
                            let by = by + if way == "between" { 0.3 } else { 0.0 };
                            layer.transform = DAffine2::from_scale_angle_translation(
                                DVec2::splat(scale),
                                0.0,
                                DVec2::new(by, by * 0.5),
                            );
                            layer.opacity = 0.9;
                            layer
                        })
                        .collect();
                    comp
                };
                let mut draw = |time: usize| {
                    let request = RenderRequest::full();
                    let frame = renderer.render_frame(&at(time), &request).unwrap();
                    gpu.device()
                        .poll(bae_gpu::wgpu::PollType::wait_indefinitely())
                        .unwrap();
                    drop(frame);
                };
                let mut run = || {
                    draw(0);
                    draw(1);
                    let mut took: Vec<f64> = (2..32)
                        .map(|time| {
                            let started = std::time::Instant::now();
                            draw(time);
                            started.elapsed().as_secs_f64() * 1000.0
                        })
                        .collect();
                    took.sort_by(f64::total_cmp);
                    took[took.len() / 4]
                };
                let took = if whole {
                    with_pictures_kept_whole(run)
                } else {
                    run()
                };
                let stats = renderer.media_library().cache().stats();
                let pool = renderer.pool_stats();
                println!(
                    "{name:14} {way:10} {:6} {took:6.1} ms a frame, pictures {:5} MiB, frame {:5} MiB",
                    if whole { "whole" } else { "kept" },
                    stats.bytes >> 20,
                    pool.bytes >> 20,
                );
                renderer.media_library().cache().clear();
            }
        }
    }
}
