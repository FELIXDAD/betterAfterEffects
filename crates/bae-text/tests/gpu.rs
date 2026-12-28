//! Text drawn on the GPU through Vello, via bae-render's testing entry (the same
//! `LayerSource::render` path the renderer uses). Skips without an adapter, on
//! software adapters (WARP: Vello's compute pipelines crash the process there),
//! or without the needed system fonts; `BAE_REQUIRE_GPU=1` makes a missing
//! adapter a failure.

use std::sync::Arc;

use bae_gpu::{GpuContext, wgpu};
use bae_model::{TextDocument, Time};
use bae_render::{IRect, LayerSource, SourceRequest, testing};
use bae_text::render::{TextProvider, TextSource};
use bae_text::{FontMatch, FontSystem, TEXT_PROVIDER, layout_text};

fn gpu() -> Option<Arc<GpuContext>> {
    let ctx = bae_gpu::testing::shared_context()?;
    if ctx.adapter_info().device_type == wgpu::DeviceType::Cpu {
        eprintln!(
            "skipping Vello GPU test on software adapter {:?}",
            ctx.adapter_info().name
        );
        return None;
    }
    Some(ctx)
}

fn doc(text: &str) -> TextDocument {
    {
        let mut doc = TextDocument::new(text, "PingFangSC-Regular", 64.0);
        doc.style.fill_color = [1., 0., 0., 1.];
        doc
    }
}

/// Renders `roi` (layer pixels) at full resolution through the trait and
/// returns the straight RGBA texels of `roi ∩ bounds`, row major, and the width.
fn render(gpu: &Arc<GpuContext>, source: &TextSource, roi: IRect) -> (Vec<[f32; 4]>, u32) {
    let request = SourceRequest {
        roi,
        scale: 1.0,
        time: Time::ZERO,
    };
    let image = testing::render_source(gpu, source, &request).expect("render");
    let pixels = testing::read_pixels(gpu, &image).expect("readback");
    (pixels, image.texel_size()[0])
}

/// Fraction of texels that are (mostly) opaque.
fn coverage(pixels: &[[f32; 4]]) -> f64 {
    pixels.iter().filter(|p| p[3] > 0.5).count() as f64 / pixels.len() as f64
}

fn is(p: [f32; 4], rgba: [f32; 4]) -> bool {
    p.iter().zip(rgba).all(|(a, b)| (a - b).abs() < 0.01)
}

#[test]
fn placed_glyphs_reuse_only_matching_coverage() {
    let Some(gpu) = gpu() else { return };
    let source = TextSource::new(Arc::new(layout_text(&mut FontSystem::new(), &doc("HM"))));
    let render = |origin: i32, phase: f64| {
        let bounds = IRect::new(origin, 0, origin + 240, 144);
        let placed = source
            .placed([2., 0., 0., 2., f64::from(origin) + phase, 108.], bounds)
            .unwrap();
        let request = SourceRequest {
            roi: bounds,
            scale: 1. / 3.,
            time: Time::ZERO,
        };
        testing::render_source(&gpu, placed.as_ref(), &request).unwrap()
    };
    let first = render(0, 0.25);
    let moved = render(3, 0.25);
    assert_eq!(first.texture, moved.texture);
    assert_eq!(moved.rect.x0, 3);
    let subpixel = render(3, 0.75);
    assert_ne!(moved.texture, subpixel.texture);
}

#[test]
fn chinese_text_renders_above_the_baseline() {
    let Some(gpu) = gpu() else { return };
    let mut fonts = FontSystem::new();
    if fonts.resolve("PingFangSC-Regular") == FontMatch::Missing
        && fonts.resolve("MicrosoftYaHei") == FontMatch::Missing
    {
        eprintln!("skipping: no Chinese system font");
        return;
    }
    let layout = Arc::new(layout_text(&mut fonts, &doc("中文")));
    let source = TextSource::new(layout.clone());
    let bounds = source.bounds();
    // Drawn around the origin: ink above the baseline is at negative y.
    assert!(
        bounds.y0 < -40 && bounds.y1 > 0 && bounds.y1 < 30,
        "{bounds:?}"
    );
    // Tight ink bounds: the left side bearing keeps x0 slightly right of 0.
    assert!(
        bounds.x0 >= -1 && bounds.x0 < 15 && bounds.x1 > 100,
        "{bounds:?}"
    );
    let (px, width) = render(&gpu, &source, bounds);
    assert_eq!(px.len() as u32, width * bounds.height());
    let c = coverage(&px);
    assert!(c > 0.15 && c < 0.8, "ink coverage {c}");
    // Straight alpha: every fully covered pixel carries the fill colour.
    assert!(
        px.iter()
            .filter(|p| p[3] > 0.99)
            .all(|p| is(*p, [1.0, 0.0, 0.0, 1.0]))
    );
    // The last row (the anti-aliasing margin below the ink) is empty.
    let below = &px[px.len() - width as usize..];
    assert!(below.iter().all(|p| p[3] == 0.0));
}

#[test]
fn stroke_and_faux_bold_add_ink() {
    let Some(gpu) = gpu() else { return };
    let mut fonts = FontSystem::new();
    let plain = Arc::new(layout_text(&mut fonts, &doc("Hi 中")));
    if plain.is_empty() {
        eprintln!("skipping: nothing laid out");
        return;
    }
    let mut stroked_doc = doc("Hi 中");
    stroked_doc.style.stroke_color = Some([1.0, 1.0, 1.0, 1.0]);
    stroked_doc.style.stroke_width = 6.0;
    let stroked = Arc::new(layout_text(&mut fonts, &stroked_doc));
    let mut bold_doc = doc("Hi 中");
    bold_doc.style.faux_bold = true;
    let bold = Arc::new(layout_text(&mut fonts, &bold_doc));

    // Render all three over the same region so coverage is comparable.
    let region = TextSource::new(stroked.clone()).bounds();
    let ink = |layout: &Arc<bae_text::TextLayout>| {
        let (px, _) = render(&gpu, &TextSource::new(layout.clone()), region);
        px.iter().filter(|p| p[3] > 0.5).count()
    };
    let (p, s, b) = (ink(&plain), ink(&stroked), ink(&bold));
    assert!(s > p, "stroke adds ink: {s} vs {p}");
    assert!(b > p, "faux bold adds ink: {b} vs {p}");
    // The stroke (white) is under the fill (red) by default: some white shows.
    let (px, _) = render(&gpu, &TextSource::new(stroked), region);
    assert!(px.iter().any(|p| is(*p, [1.0, 1.0, 1.0, 1.0])));
    assert!(px.iter().any(|p| is(*p, [1.0, 0.0, 0.0, 1.0])));
}

/// The characters' own scale makes letters larger, not their stroke: an "I"
/// at a Vertical Scale of 300 % with an 8 px stroke is 137 px high in AE
/// 26.2.1 (51 at 100 %) and 31 with its full stop wide at both.
#[test]
fn a_stroke_is_as_wide_on_a_stretched_character() {
    let Some(gpu) = gpu() else { return };
    let mut fonts = FontSystem::new();
    if fonts.resolve("ArialMT") == FontMatch::Missing {
        eprintln!("skipping: no Arial");
        return;
    }
    for (vertical, high) in [(100., 51), (300., 137)] {
        let mut doc = TextDocument::new("I.", "ArialMT", 60.);
        doc.style.fill_color = [1.; 4];
        doc.style.stroke_color = Some([1., 0., 0., 1.]);
        doc.style.stroke_width = 8.;
        doc.style.stroke_over_fill = true;
        doc.style.vertical_scale = vertical;
        let source = TextSource::new(Arc::new(layout_text(&mut fonts, &doc)));
        let bounds = source.bounds();
        let (px, width) = render(&gpu, &source, bounds);
        let lit = |rows: bool| {
            let on = (px.iter().enumerate())
                .filter(|(_, p)| p[3] > 0.5)
                .map(|(i, _)| match rows {
                    true => i / width as usize,
                    false => i % width as usize,
                });
            on.clone().max().unwrap() - on.min().unwrap() + 1
        };
        let (wide, tall) = (lit(false), lit(true));
        assert!(
            tall.abs_diff(high) <= 1 && wide.abs_diff(31) <= 1,
            "{wide} x {tall}, AE 31 x {high}"
        );
        // Nothing of it is outside its bounds.
        let row = |y: u32| &px[(y * width) as usize..((y + 1) * width) as usize];
        assert!(row(0).iter().all(|p| p[3] == 0.));
        // (Its bounds have room for sharp corners; no more on a larger character.)
        assert!(bounds.height() as usize - tall <= 16, "{bounds:?}");
    }
}

/// How much larger faux bold makes the letters as AE 26.2.1 draws them, in
/// pixels (`saveFrameToPng`, 300 px, white): half of what it says of their box.
#[test]
fn faux_bold_is_as_thick_as_in_after_effects() {
    let Some(gpu) = gpu() else { return };
    let mut fonts = FontSystem::new();
    for (font, text, ae) in [
        ("ArialMT", "Rg", 10_188.0),
        ("STHeitiSC-Medium", "体国", 22_238.0),
        ("HiraginoSansGB-W3", "体国", 23_282.0),
    ] {
        if !matches!(fonts.resolve(font), FontMatch::Found(_)) {
            continue; // not on this machine
        }
        let mut ink = |bold: bool| {
            let mut doc = TextDocument::new(text, font, 300.0);
            doc.style.fill_color = [1.0; 4];
            doc.style.faux_bold = bold;
            let source = TextSource::new(Arc::new(layout_text(&mut fonts, &doc)));
            let (px, _) = render(&gpu, &source, source.bounds());
            px.iter().map(|p| f64::from(p[3])).sum::<f64>()
        };
        let grown = ink(true) - ink(false);
        assert!((grown / ae - 1.0).abs() < 0.03, "{font}: {grown}, AE {ae}");
    }
}

#[test]
fn provider_lays_out_documents_and_caches_by_hash() {
    use bae_model::PrimPath;
    use bae_render::{CustomContent, SourceProvider};
    let provider = TextProvider::new();
    let content = CustomContent {
        provider: TEXT_PROVIDER.to_owned(),
        prim: PrimPath::new("/comps/main/layers/title").unwrap(),
        size: None,
        hash: 7,
        data: Arc::new(doc("Title 标题")),
    };
    let a = provider.source(&content).unwrap();
    let b = provider.source(&content).unwrap();
    assert!(Arc::ptr_eq(&a, &b));
    let bad = CustomContent {
        data: Arc::new(1_u8),
        hash: 8,
        ..content
    };
    assert!(provider.source(&bad).is_err());
}

#[test]
fn evaluated_text_layer_reaches_the_provider() {
    use bae_anim::evaluate_comp;
    use bae_model::{FrameRate, PrimPath, Time, Value};
    use bae_render::fixture::SceneBuilder;
    use bae_render::{CustomContent, SourceProvider};

    let mut b = SceneBuilder::new();
    let comp = b
        .comp(
            "main",
            640,
            360,
            FrameRate::FPS_30,
            Time::from_flicks(Time::FLICKS_PER_SECOND),
        )
        .unwrap();
    let layer = b.layer(&comp, "title", "text", None).unwrap();
    b.set(
        &layer,
        "text:source",
        Value::TextDocument(Box::new(doc("你好 BAE"))),
    )
    .unwrap();
    let mut stage = b.into_stage();
    let registry = bae_model::CommandRegistry::with_builtins();
    let author = bae_model::AuthorId::new("user:test").unwrap();
    let group = registry
        .execute(
            &mut stage,
            &author,
            "text.create_animator",
            serde_json::json!({"layer":layer, "name":"rise"}),
        )
        .unwrap()
        .output;
    registry.execute(&mut stage,&author,"attr.set",serde_json::json!({"path":group["path"], "attr":"animator:position","value":Value::Vec3([10.0,20.0,0.0])})).unwrap();
    let evaluated = evaluate_comp(&stage, &comp, Time::ZERO).unwrap();
    let l = evaluated.layer(&layer).unwrap();
    assert_eq!(l.text.as_ref().map(|d| d.text.as_str()), Some("你好 BAE"));

    let provider = TextProvider::new();
    let content = CustomContent {
        provider: TEXT_PROVIDER.to_owned(),
        prim: PrimPath::new(layer.as_str()).unwrap(),
        size: None,
        hash: 1,
        data: Arc::new(l.clone()),
    };
    let layout = provider.layout_of(&content).unwrap();
    assert_eq!(layout.chars.len(), 6);
    let base = provider.layout(l.text.as_deref().unwrap());
    let delta = kurbo::Vec2::new(10., 20.);
    assert_eq!(layout.bounds(true), base.bounds(true).map(|r| r + delta));
    assert_ne!(layout.content_hash(), base.content_hash());
    assert!(provider.source(&content).is_ok());
}

/// Per-character 3D (AE): an animator's Y Rotation turns every character on
/// its own axis, seen through the comp's camera, so 60° leaves each about
/// half as wide; without Per-character 3D the layer stays flat.
#[test]
fn per_character_3d_turns_each_character_in_3d() {
    use bae_model::{FrameRate, Value};
    use bae_render::fixture::SceneBuilder;
    use bae_render::{AnimEvaluator, CompEvaluator as _, OutputAlpha, RenderRequest, Renderer};
    let Some(gpu) = gpu() else { return };
    if FontSystem::new().resolve("ArialMT") == FontMatch::Missing {
        eprintln!("skipping: no Arial");
        return;
    }
    let mut r = Renderer::new(gpu);
    r.providers_mut().register(Arc::new(TextProvider::new()));
    let mut frame = |per_char: bool| {
        let mut b = SceneBuilder::new();
        let comp = b
            .comp("main", 480, 200, FrameRate::FPS_30, Time::ONE_SECOND)
            .unwrap();
        let layer = b.layer(&comp, "title", "text", None).unwrap();
        let mut text = TextDocument::new("BAE 3D", "ArialMT", 110.0);
        text.style.fill_color = [1., 0.6, 0.1, 1.];
        b.set(&layer, "text:source", Value::TextDocument(Box::new(text)))
            .unwrap();
        b.set(&layer, "three_d", Value::Bool(true)).unwrap();
        b.set(&layer, "text:per_char_3d", Value::Bool(per_char))
            .unwrap();
        b.set(&layer, "transform:position", Value::Vec3([40., 140., 0.]))
            .unwrap();
        b.solid_layer(&comp, "bg", [0.1, 0.1, 0.12, 1.], [480, 200], [0., 0.])
            .unwrap();
        let mut stage = b.into_stage();
        let registry = bae_model::CommandRegistry::with_builtins();
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let animator = registry
            .execute(
                &mut stage,
                &author,
                "text.create_animator",
                serde_json::json!({"layer": layer, "name": "turn"}),
            )
            .unwrap()
            .output["path"]
            .clone();
        registry
            .execute(
                &mut stage,
                &author,
                "attr.set",
                serde_json::json!({"path": animator, "attr": "animator:rotation_y",
                    "value": Value::Float(60.0)}),
            )
            .unwrap();
        let rc = AnimEvaluator::new(None)
            .evaluate(&stage, &comp, Time::ZERO)
            .unwrap();
        let frame = r.render_frame(&rc, &RenderRequest::full()).unwrap();
        r.read_rgba8(&frame, OutputAlpha::Straight).unwrap()
    };
    let flat = frame(false);
    let turned = frame(true);
    let ink =
        |img: &bae_gpu::transfer::ImageData| img.data.chunks(4).filter(|p| p[0] > 128).count();
    let (flat_ink, turned_ink) = (ink(&flat), ink(&turned));
    assert!(flat_ink > 5000, "the text draws: {flat_ink}");
    assert!(
        turned_ink > flat_ink / 4 && turned_ink < flat_ink * 3 / 4,
        "each character turned 60°: {turned_ink} of {flat_ink}"
    );
}

/// Animate Text > Blur: the selected characters (here the second half) are
/// blurred, softening their edges into wide ramps; the others stay sharp.
#[test]
fn animated_blur_softens_the_selected_characters() {
    use bae_model::{FrameRate, Value};
    use bae_render::fixture::SceneBuilder;
    use bae_render::{AnimEvaluator, CompEvaluator as _, OutputAlpha, RenderRequest, Renderer};
    let Some(gpu) = gpu() else { return };
    if FontSystem::new().resolve("ArialMT") == FontMatch::Missing {
        eprintln!("skipping: no Arial");
        return;
    }
    let mut r = Renderer::new(gpu);
    r.providers_mut().register(Arc::new(TextProvider::new()));
    let mut frame = |blur: f64| {
        let mut b = SceneBuilder::new();
        let comp = b
            .comp("main", 480, 200, FrameRate::FPS_30, Time::ONE_SECOND)
            .unwrap();
        let layer = b.layer(&comp, "title", "text", None).unwrap();
        let mut text = TextDocument::new("BLUR", "ArialMT", 120.0);
        text.style.fill_color = [1., 0.6, 0.1, 1.];
        b.set(&layer, "text:source", Value::TextDocument(Box::new(text)))
            .unwrap();
        b.set(&layer, "transform:position", Value::Vec3([60., 145., 0.]))
            .unwrap();
        b.solid_layer(&comp, "bg", [0.1, 0.1, 0.12, 1.], [480, 200], [0., 0.])
            .unwrap();
        let mut stage = b.into_stage();
        let registry = bae_model::CommandRegistry::with_builtins();
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let mut run = |id: &str, params: serde_json::Value| {
            registry
                .execute(&mut stage, &author, id, params)
                .unwrap()
                .output
        };
        let animator = run(
            "text.create_animator",
            serde_json::json!({"layer": layer, "name": "soften"}),
        )["path"]
            .clone();
        let selector = format!("{}/range", animator.as_str().unwrap());
        run(
            "attr.set",
            serde_json::json!({"path": selector, "attr": "start", "value": Value::Float(50.0)}),
        );
        run(
            "attr.set",
            serde_json::json!({"path": animator, "attr": "animator:blur",
                "value": Value::Vec2([blur, blur])}),
        );
        let rc = AnimEvaluator::new(None)
            .evaluate(&stage, &comp, Time::ZERO)
            .unwrap();
        let frame = r.render_frame(&rc, &RenderRequest::full()).unwrap();
        r.read_rgba8(&frame, OutputAlpha::Straight).unwrap()
    };
    let sharp = frame(0.0);
    let blurred = frame(20.0);
    // Texels between the background and the fill, over "BL" (x < 180) and
    // over "UR" (x ≥ 240).
    let soft = |img: &bae_gpu::transfer::ImageData, right: bool| {
        img.data
            .chunks(4)
            .enumerate()
            .filter(|(i, _)| if right { i % 480 >= 240 } else { i % 480 < 180 })
            .filter(|(_, p)| p[0] > 50 && p[0] < 200)
            .count()
    };
    assert!(
        soft(&blurred, true) > 4 * soft(&sharp, true),
        "the right half is blurred"
    );
    let (l0, l1) = (soft(&sharp, false), soft(&blurred, false));
    assert!(l1 < l0 * 2, "the left half stays sharp: {l1} vs {l0}");
}

/// Animate Text > Variable Font Axes: Font Axis Weight +300 on the second
/// half (STIX Two Text, Regular 400 → Bold 700) makes those characters
/// heavier; the first half keeps its ink.
#[test]
fn font_axis_weight_thickens_the_selected_characters() {
    use bae_model::{FrameRate, Value};
    use bae_render::fixture::SceneBuilder;
    use bae_render::{AnimEvaluator, CompEvaluator as _, OutputAlpha, RenderRequest, Renderer};
    let Some(gpu) = gpu() else { return };
    if FontSystem::new().axes("STIX Two Text").is_empty() {
        eprintln!("skipping: no variable STIX Two Text");
        return;
    }
    let mut r = Renderer::new(gpu);
    r.providers_mut().register(Arc::new(TextProvider::new()));
    let mut frame = |weight: f64| {
        let mut b = SceneBuilder::new();
        let comp = b
            .comp("main", 480, 200, FrameRate::FPS_30, Time::ONE_SECOND)
            .unwrap();
        let layer = b.layer(&comp, "title", "text", None).unwrap();
        let mut text = TextDocument::new("Weight", "STIX Two Text", 110.0);
        text.style.fill_color = [1., 0.6, 0.1, 1.];
        b.set(&layer, "text:source", Value::TextDocument(Box::new(text)))
            .unwrap();
        b.set(&layer, "transform:position", Value::Vec3([40., 135., 0.]))
            .unwrap();
        b.solid_layer(&comp, "bg", [0.1, 0.1, 0.12, 1.], [480, 200], [0., 0.])
            .unwrap();
        let mut stage = b.into_stage();
        let registry = bae_model::CommandRegistry::with_builtins();
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let mut run = |id: &str, params: serde_json::Value| {
            registry
                .execute(&mut stage, &author, id, params)
                .unwrap()
                .output
        };
        let animator = run(
            "text.create_animator",
            serde_json::json!({"layer": layer, "name": "weigh"}),
        )["path"]
            .clone();
        let selector = format!("{}/range", animator.as_str().unwrap());
        run(
            "attr.set",
            serde_json::json!({"path": selector, "attr": "start", "value": Value::Float(50.0)}),
        );
        run(
            "attr.set",
            serde_json::json!({"path": animator, "attr": "animator:axis:wght",
                "value": Value::Float(weight)}),
        );
        let rc = AnimEvaluator::new(None)
            .evaluate(&stage, &comp, Time::ZERO)
            .unwrap();
        let frame = r.render_frame(&rc, &RenderRequest::full()).unwrap();
        r.read_rgba8(&frame, OutputAlpha::Straight).unwrap()
    };
    let regular = frame(0.0);
    let bold = frame(300.0);
    // Ink over "Wei" (x < 200) and over "ght" (x ≥ 240).
    let ink = |img: &bae_gpu::transfer::ImageData, right: bool| {
        img.data
            .chunks(4)
            .enumerate()
            .filter(|(i, _)| if right { i % 480 >= 240 } else { i % 480 < 200 })
            .filter(|(_, p)| p[0] > 128)
            .count()
    };
    let (r0, r1) = (ink(&regular, true), ink(&bold, true));
    assert!(r0 > 1000, "the text draws: {r0}");
    assert!(r1 * 10 > r0 * 13, "the second half is bolder: {r1} vs {r0}");
    let (l0, l1) = (ink(&regular, false), ink(&bold, false));
    assert!(
        l1.abs_diff(l0) * 20 < l0,
        "the first half keeps its weight: {l1} vs {l0}"
    );
}

/// Character panel Horizontal / Vertical Scale: "Scale" at 160 % horizontal
/// and 60 % vertical draws wider and shorter than at 100 %.
#[test]
fn character_scales_stretch_the_drawn_text() {
    use bae_model::{FrameRate, Value};
    use bae_render::fixture::SceneBuilder;
    use bae_render::{AnimEvaluator, CompEvaluator as _, OutputAlpha, RenderRequest, Renderer};
    let Some(gpu) = gpu() else { return };
    if FontSystem::new().resolve("ArialMT") == FontMatch::Missing {
        eprintln!("skipping: no Arial");
        return;
    }
    let mut r = Renderer::new(gpu);
    r.providers_mut().register(Arc::new(TextProvider::new()));
    let mut frame = |h: f64, v: f64| {
        let mut b = SceneBuilder::new();
        let comp = b
            .comp("main", 480, 200, FrameRate::FPS_30, Time::ONE_SECOND)
            .unwrap();
        let layer = b.layer(&comp, "title", "text", None).unwrap();
        let mut text = TextDocument::new("Scale", "ArialMT", 90.0);
        text.style.fill_color = [1., 0.6, 0.1, 1.];
        text.style.horizontal_scale = h;
        text.style.vertical_scale = v;
        b.set(&layer, "text:source", Value::TextDocument(Box::new(text)))
            .unwrap();
        b.set(&layer, "transform:position", Value::Vec3([30., 130., 0.]))
            .unwrap();
        b.solid_layer(&comp, "bg", [0.1, 0.1, 0.12, 1.], [480, 200], [0., 0.])
            .unwrap();
        let stage = b.into_stage();
        let rc = AnimEvaluator::new(None)
            .evaluate(&stage, &comp, Time::ZERO)
            .unwrap();
        let frame = r.render_frame(&rc, &RenderRequest::full()).unwrap();
        r.read_rgba8(&frame, OutputAlpha::Straight).unwrap()
    };
    let plain = frame(100.0, 100.0);
    let scaled = frame(160.0, 60.0);
    // Columns and rows with ink.
    let extent = |img: &bae_gpu::transfer::ImageData| {
        let (mut x0, mut x1, mut y0, mut y1) = (usize::MAX, 0, usize::MAX, 0);
        for (i, p) in img.data.chunks(4).enumerate() {
            if p[0] > 128 {
                let (x, y) = (i % 480, i / 480);
                (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
            }
        }
        ((x1 - x0) as f64, (y1 - y0) as f64)
    };
    let ((w0, h0), (w1, h1)) = (extent(&plain), extent(&scaled));
    assert!((w1 / w0 - 1.6).abs() < 0.05, "1.6 × as wide: {w1} vs {w0}");
    assert!((h1 / h0 - 0.6).abs() < 0.05, "0.6 × as tall: {h1} vs {h0}");
}

/// A 3D title 50 times its size still draws, and its shadow falls behind it.
#[test]
fn enormous_text_casts_its_shadow() {
    use bae_model::{FrameRate, Value};
    use bae_render::fixture::SceneBuilder;
    use bae_render::{AnimEvaluator, CompEvaluator as _, OutputAlpha, RenderRequest, Renderer};
    let Some(gpu) = gpu() else { return };
    if FontSystem::new().resolve("ArialMT") == FontMatch::Missing {
        eprintln!("skipping: no Arial");
        return;
    }
    let mut r = Renderer::new(gpu);
    r.providers_mut().register(Arc::new(TextProvider::new()));
    // Casts Shadows: Off, Only (the text itself is not drawn).
    let [lit, shaded] = [0, 2].map(|casts| {
        let mut b = SceneBuilder::new();
        let comp = b
            .comp("main", 480, 200, FrameRate::FPS_30, Time::ONE_SECOND)
            .unwrap();
        let light = b.layer(&comp, "lamp", "light", None).unwrap();
        for (attr, value) in [
            ("light:type", Value::Enum("point".into())),
            ("light:casts_shadows", Value::Bool(true)),
            ("transform:position", Value::Vec3([240., 100., -400.])),
        ] {
            b.set(&light, attr, value).unwrap();
        }
        let layer = b.layer(&comp, "title", "text", None).unwrap();
        let mut text = TextDocument::new("I love shadows", "ArialMT", 110.0);
        text.style.fill_color = [1.; 4];
        for (attr, value) in [
            ("text:source", Value::TextDocument(Box::new(text))),
            ("three_d", Value::Bool(true)),
            ("material:casts_shadows", Value::Int(casts)),
            ("transform:scale", Value::Vec3([5000., 5000., 100.])),
            // The stem of the I, 500 wide, over the middle of the frame.
            ("transform:position", Value::Vec3([-520., 2100., -50.])),
        ] {
            b.set(&layer, attr, value).unwrap();
        }
        let wall = b
            .solid_layer(&comp, "wall", [1.; 4], [480, 200], [0., 0.])
            .unwrap();
        b.set(&wall, "three_d", Value::Bool(true)).unwrap();
        let rc = AnimEvaluator::new(None)
            .evaluate(&b.into_stage(), &comp, Time::ZERO)
            .unwrap();
        let frame = r.render_frame(&rc, &RenderRequest::full()).unwrap();
        let img = r.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
        img.pixel(240, 100)[0]
    });
    assert!(
        lit > 100 && shaded == 0,
        "lit {lit}, in the shadow {shaded}"
    );
}

/// Text with more characters than Vello has room for in one render is drawn in parts, each with
/// the characters that show there: all of them come out, as each is where it stands alone.
#[test]
fn text_that_is_too_much_for_one_render_is_all_there() {
    let Some(gpu) = gpu() else { return };
    let line = "Many small letters, @&%$ and more of them 0123456789 ".repeat(8);
    let text = |lines: usize| {
        let mut doc = TextDocument::new(vec![line.trim(); lines].join("\r"), "ArialMT", 9.0);
        doc.style.fill_color = [1., 0., 0., 1.];
        doc.style.stroke_color = Some([0., 0., 1., 1.]);
        doc.style.stroke_width = 0.5;
        doc.style.leading = Some(9.0);
        TextSource::new(Arc::new(layout_text(&mut FontSystem::new(), &doc)))
    };
    let (few, many) = (text(20), text(230));
    let rows = |source: &TextSource, from: i32| {
        let b = source.bounds();
        let roi = IRect::new(b.x0, from, b.x1, from + 9 * 12);
        render(&gpu, source, roi).0
    };
    let whole = many.bounds();
    let request = SourceRequest {
        roi: whole,
        scale: 1.0,
        time: Time::ZERO,
    };
    let image = testing::render_source(&gpu, &many, &request).expect("drawn in parts");
    let pixels = testing::read_pixels(&gpu, &image).unwrap();
    let wide = image.texel_size()[0] as usize;
    // Twelve lines of a text that fits, and the same lines further down in the one that does not.
    let from = few.bounds().y0;
    let alone = rows(&few, from + 9);
    for line in [1, 100, 210] {
        let at = (from + 9 * line - whole.y0) as usize * wide;
        let there = &pixels[at..at + alone.len()];
        let shown = |p: &[f32; 4]| [p[0] * p[3], p[1] * p[3], p[2] * p[3], p[3]];
        let off = there.iter().zip(&alone).filter(|(a, b)| {
            let (a, b) = (shown(a), shown(b));
            (0..4).any(|i| (a[i] - b[i]).abs() > 0.02)
        });
        assert_eq!(off.count(), 0, "from line {line}");
    }
}

/// Animated characters are blurred like layers that go as far, by up to 128 places, not by the
/// comp's 16 samples: no copies of them can be told apart (AE 26.2.1). Their opacity is the one
/// they have as the shutter opens.
#[test]
fn animated_characters_leave_no_copies() {
    use bae_model::{FrameRate, Keyframe, Value};
    use bae_render::fixture::SceneBuilder;
    use bae_render::{AnimEvaluator, CompEvaluator as _, OutputAlpha, RenderRequest, Renderer};
    let Some(gpu) = gpu() else { return };
    if FontSystem::new().resolve("ArialMT") == FontMatch::Missing {
        eprintln!("skipping: no Arial");
        return;
    }
    let mut r = Renderer::new(gpu);
    r.providers_mut().register(Arc::new(TextProvider::new()));
    let mut column = |opacity: Option<[f64; 2]>| -> Vec<u8> {
        let mut b = SceneBuilder::new();
        let second = Time::ONE_SECOND;
        let comp = (b.comp("main", 200, 700, FrameRate::FPS_25, second)).unwrap();
        b.set(&comp, "motion_blur", Value::Bool(true)).unwrap();
        let layer = b.layer(&comp, "title", "text", None).unwrap();
        b.set(&layer, "motion_blur", Value::Bool(true)).unwrap();
        let mut text = TextDocument::new("—", "ArialMT", 100.0);
        text.style.fill_color = [1.; 4];
        b.set(&layer, "text:source", Value::TextDocument(Box::new(text)))
            .unwrap();
        b.set(&layer, "transform:position", Value::Vec3([50., 350., 0.]))
            .unwrap();
        let mut stage = b.into_stage();
        let registry = bae_model::CommandRegistry::with_builtins();
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let mut run = |id: &str, params: serde_json::Value| {
            registry
                .execute(&mut stage, &author, id, params)
                .unwrap()
                .output
        };
        let new = serde_json::json!({"layer": layer, "name": "move"});
        let animator = run("text.create_animator", new)["path"].clone();
        let mut key = |attr: &str, time: Time, value: Value| {
            let keyframe = serde_json::to_value(Keyframe::linear(value)).unwrap();
            let params = serde_json::json!({"path": animator, "attr": attr,
                "time": time.flicks(), "keyframe": keyframe});
            run("key.set", params);
        };
        // 400 px while the shutter is open: 20 000 px a second, half way in the middle.
        for (time, y) in [(Time::ZERO, -10_000.), (second, 10_000.)] {
            key("animator:position", time, Value::Vec3([0., y, 0.]));
        }
        for (frame, value) in [12, 13].into_iter().zip(opacity.into_iter().flatten()) {
            let time = FrameRate::FPS_25.frame_to_time(frame);
            key("animator:opacity", time, Value::Float(value));
        }
        // Between two frames: the character is in the middle of the comp.
        let middle = Time::from_flicks(second.flicks() / 2);
        let rc = AnimEvaluator::new(None)
            .evaluate(&stage, &comp, middle)
            .unwrap();
        let frame = r.render_frame(&rc, &RenderRequest::full()).unwrap();
        let picture = r.read_rgba8(&frame, OutputAlpha::Premultiplied).unwrap();
        let alpha = |y: usize| picture.data[(y * 200 + 100) * 4 + 3];
        (0..700).map(alpha).collect()
    };
    let light = |column: &[u8]| column.iter().map(|a| f64::from(*a)).sum::<f64>();
    let moved = column(None);
    let lit: Vec<usize> = (0..700).filter(|y| moved[*y] > 0).collect();
    let (first, last) = (lit[0], lit[lit.len() - 1]);
    assert!((395..420).contains(&(last - first)), "{first} to {last}");
    // Sixteen copies of a dash 7 px high would leave gaps of 18 px.
    let inside = &moved[first + 12..last - 12];
    let (least, most) = (inside.iter().min().unwrap(), inside.iter().max().unwrap());
    assert!(*least > 0 && most - least <= 3, "{least} to {most}");
    // Fading in from the frame before to the one after: 25 % as the shutter opens.
    let faded = light(&column(Some([0., 100.]))) / light(&moved);
    assert!((faded - 0.25).abs() < 0.08, "{faded}");
}
