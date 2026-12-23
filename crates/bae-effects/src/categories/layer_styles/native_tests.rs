use std::cell::Cell;

use bae_model::{PrimPath, Value, layer_styles::RENDER_ID};
use bae_render::{
    BitDepth, BlendMode, LayerCache, LayerContent, RenderComp, RenderEffect, RenderLayer,
    RenderRequest, Renderer, RendererConfig, WorkFormat,
};
use glam::{DAffine2, DVec2};

thread_local! {
    /// Final passes written into the backdrop (`overwrite`).
    pub(super) static IN_PLACE: Cell<u32> = const { Cell::new(0) };
}

thread_local! {
    /// Layers drawn by the light kernel; `None`: it is not used.
    static LIGHT: Cell<Option<u32>> = const { Cell::new(Some(0)) };
}

pub(super) fn light(chosen: Option<u32>) -> Option<u32> {
    let count = LIGHT.get()?;
    LIGHT.set(Some(count + u32::from(chosen.is_some())));
    chosen
}

thread_local! {
    /// The same of the kernels for what most styles need.
    static FEW: Cell<Option<u32>> = const { Cell::new(Some(0)) };
}

pub(super) fn few(chosen: bool) -> bool {
    FEW.get()
        .inspect(|count| FEW.set(Some(count + u32::from(chosen))))
        .is_some()
        && chosen
}

/// Styled layers (drop shadow and stroke) over turned layers in blending
/// modes that read the backdrop, as in the playback survey: the top one, with
/// its shadow `distance` away, and with `two` one more lower down.
fn comp(distance: f64, two: bool) -> RenderComp {
    let path = PrimPath::new("/comps/C").unwrap();
    let mut comp = RenderComp::new(path.clone(), 96, 64);
    let modes = [
        BlendMode::Multiply,
        BlendMode::Overlay,
        BlendMode::Difference,
        BlendMode::SoftLight,
        BlendMode::ColorDodge,
        BlendMode::Screen,
    ];
    for (i, mode) in modes.into_iter().enumerate() {
        let mut layer = RenderLayer::new(
            path.child(&format!("l{i}")).unwrap(),
            LayerContent::Solid {
                color: [0.2 + 0.13 * i as f32, 0.9 - 0.11 * i as f32, 0.35, 0.8],
                width: 30,
                height: 20,
            },
        );
        layer.transform = DAffine2::from_scale_angle_translation(
            DVec2::ONE,
            0.3 + 0.41 * i as f64,
            DVec2::new(10. + 13.5 * i as f64, 8. + 7.25 * i as f64),
        );
        layer.blend_mode = mode;
        if i == 0 || (two && i == 3) {
            layer.layer_styles = Some(RenderEffect {
                path: layer.path.child("layer_styles").unwrap(),
                effect: RENDER_ID.into(),
                enabled: true,
                params: vec![
                    (100, Value::Bool(true)),
                    (102, Value::Color([0.1, 0.0, 0.4, 1.])),
                    (106, Value::Float(if i == 0 { distance } else { 5. })),
                    (108, Value::Float(3.)),
                    (900, Value::Bool(true)),
                    (902, Value::Color([1., 0.6, 0., 1.])),
                ],
            });
        }
        comp.layers.push(layer);
    }
    let mut back = RenderLayer::new(
        path.child("back").unwrap(),
        LayerContent::Solid {
            color: [0.3, 0.45, 0.7, 1.],
            width: 96,
            height: 64,
        },
    );
    back.transform = DAffine2::IDENTITY;
    comp.layers.push(back);
    comp
}

/// A renderer drawing every frame: no frame cache, and a layered cache of
/// its own (`cache`) or none.
fn renderer(gpu: &std::sync::Arc<bae_gpu::GpuContext>, cache: bool) -> Renderer {
    let mut renderer = Renderer::with_config(
        gpu.clone(),
        RendererConfig {
            frame_cache_bytes: 0,
            layer_cache: false,
            ..Default::default()
        },
    );
    if cache {
        renderer.set_layer_cache(Some(LayerCache::private(256 << 20)));
    }
    renderer
        .effects_mut()
        .register(crate::get(RENDER_ID).unwrap().effect());
    renderer
}

/// The frame's premultiplied RGBA16F texels, as bits.
fn draw(renderer: &mut Renderer, comp: &RenderComp) -> Vec<[u32; 4]> {
    let frame = renderer.render_frame(comp, &RenderRequest::full()).unwrap();
    bae_render::testing::read_pixels(renderer.gpu(), &frame.image)
        .unwrap()
        .into_iter()
        .map(|p| p.map(f32::to_bits))
        .collect()
}

/// `comp` with every backdrop copied, nothing cached.
fn copied(gpu: &std::sync::Arc<bae_gpu::GpuContext>, comp: &RenderComp) -> Vec<[u32; 4]> {
    bae_render::testing::without_writable_inputs(|| draw(&mut renderer(gpu, false), comp))
}

fn in_place() -> u32 {
    IN_PLACE.with(|n| n.replace(0))
}

#[test]
fn styles_written_into_their_backdrop_match_a_copy() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    for cache in [false, true] {
        in_place();
        let copied = copied(&gpu, &comp(5., true));
        assert_eq!(in_place(), 0);
        assert_eq!(bae_render::testing::take_drawn_onto(), 0);
        let written = draw(&mut renderer(&gpu, cache), &comp(5., true));
        // Both styled layers have layers below them: each final pass went
        // into its backdrop. The top one's backdrop starts with the lower
        // one's result: drawn onto it.
        assert_eq!(in_place(), 2, "cache {cache}");
        assert_eq!(bae_render::testing::take_drawn_onto(), 1, "cache {cache}");
        assert!(
            copied.iter().any(|p| p != &copied[0]),
            "the frame has content"
        );
        assert_eq!(written, copied, "cache {cache}");
    }
}

#[test]
fn backdrops_the_layer_cache_keeps_are_not_overwritten() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    // One styled layer over plain ones (its backdrop keeps its content key
    // from frame to frame).
    let mut renderer = renderer(&gpu, true);
    // The styled layer's shadow distance by frame, and the final passes
    // written into its backdrop (the layers below it).
    let frames = [
        // A new backdrop: written into, not kept (the styled layer is).
        (5., 1),
        // The same frame: all of it from the cache.
        (5., 0),
        // The shadow moves: the backdrop is drawn again, new to the frame
        // before (which drew nothing), written into.
        (7., 1),
        // Again: the frame before drew the same backdrop, so it is kept now
        // and copied.
        (9., 0),
        // It comes from the cache from now on. Had a frame written into it,
        // the next would show that frame's shadow.
        (11., 0),
        (13., 0),
    ];
    in_place();
    let mut counts = Vec::new();
    for (distance, _) in frames {
        assert_eq!(
            draw(&mut renderer, &comp(distance, false)),
            copied(&gpu, &comp(distance, false)),
            "distance {distance}"
        );
        counts.push(in_place());
    }
    assert_eq!(counts, frames.map(|(_, written)| written));
    // Two: the top backdrop is drawn onto the lower style's result.
    let mut renderer = self::renderer(&gpu, true);
    for distance in [5., 5., 7., 9., 11., 13.] {
        assert_eq!(
            draw(&mut renderer, &comp(distance, true)),
            copied(&gpu, &comp(distance, true)),
            "two, distance {distance}"
        );
    }
}

/// The stack finds a near outline itself and reads a far one from an image:
/// a stroke and a precise glow on either side of the limit look the same (the
/// image's distances are a fiftieth of a pixel off in places).
#[test]
fn near_and_far_outlines_draw_the_same_stroke_and_glow() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let styled = |size: f64, position: i64| {
        let mut comp = comp(5., false);
        comp.layers[0]
            .layer_styles
            .as_mut()
            .unwrap()
            .params
            .extend([
                (903, Value::Float(size)),
                (905, Value::Int(position)),
                (300, Value::Bool(true)),
                (308, Value::Int(2)),
                (310, Value::Float(size)),
            ]);
        self::draw(&mut renderer(&gpu, false), &comp)
    };
    for position in 1..=3 {
        let (near, far) = (styled(7., position), styled(7.001, position));
        let level = |p: u32| f32::from_bits(p) * 255.;
        let off = near
            .iter()
            .flatten()
            .zip(far.iter().flatten())
            .map(|(a, b)| (level(*a) - level(*b)).abs())
            .fold(0., f32::max);
        assert!(off <= 5., "position {position}: {off} levels apart");
    }
}

/// Shadows, glows, satin and bevels blur the layer's coverage alone: the same
/// bits as with its colours along, for blurs of one pass and of a pyramid.
#[test]
fn blurred_coverage_alone_has_the_same_bits() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let on = |id: u32| (id, Value::Bool(true));
    let size = |id: u32, v: f64| (id, Value::Float(v));
    for width in [1., 2., 7., 23., 60., 200.] {
        for (what, params) in [
            (
                "drop shadow",
                vec![on(100), size(108, width), size(106, 9.)],
            ),
            (
                "drop shadow, spread",
                vec![on(100), size(108, width), size(107, 40.)],
            ),
            ("inner shadow", vec![on(200), size(208, width)]),
            ("outer glow", vec![on(300), size(310, width)]),
            ("inner glow", vec![on(400), size(411, width)]),
            ("satin", vec![on(600), size(606, width)]),
            ("bevel", vec![on(500), size(505, width)]),
            (
                "bevel, softened",
                vec![on(500), size(505, width), size(506, 6.), on(100)],
            ),
        ] {
            let mut comp = comp(5., false);
            comp.layers[0].layer_styles.as_mut().unwrap().params = params;
            let alone = draw(&mut renderer(&gpu, false), &comp);
            crate::blur::WHOLE_COLOR.with(|w| w.set(true));
            let whole = draw(&mut renderer(&gpu, false), &comp);
            crate::blur::WHOLE_COLOR.with(|w| w.set(false));
            assert_eq!(alone, whole, "{what}, {width}");
        }
    }
}

/// Styled layers right on top of each other: each is written into the result
/// of the one below, not a whole new frame each, and the picture has the same
/// bits; also where a cache keeps one of the results.
#[test]
fn styled_layers_in_a_row_are_written_in_place() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let scene = |distance: f64| {
        let mut comp = comp(distance, true);
        let styles = comp.layers[0].layer_styles.clone();
        for (i, layer) in comp.layers.iter_mut().take(5).enumerate() {
            layer.layer_styles = styles.clone();
            let own = &mut layer.layer_styles.as_mut().unwrap().params;
            own.push((106, Value::Float(distance + i as f64)));
        }
        comp
    };
    in_place();
    let copied = |distance| copied(&gpu, &scene(distance));
    let first = copied(5.);
    assert_eq!(in_place(), 0);
    assert_eq!(draw(&mut renderer(&gpu, false), &scene(5.)), first);
    assert_eq!(in_place(), 5);
    // What the layered cache keeps is not overwritten.
    let mut kept = renderer(&gpu, true);
    for distance in [5., 5., 7., 7., 7., 9., 5.] {
        assert_eq!(
            draw(&mut kept, &scene(distance)),
            copied(distance),
            "distance {distance}"
        );
    }
    // Only the top one changes: the others come from the cache.
    for change in 1..4 {
        let mut comp = scene(5.);
        let top = comp.layers[0].layer_styles.as_mut().unwrap();
        top.params.push((106, Value::Float(f64::from(change) * 3.)));
        let copied = self::copied(&gpu, &comp);
        assert_eq!(draw(&mut kept, &comp), copied, "change {change}");
    }
}

/// So do the even tiles skipped in a large layer's blur, at its edges and
/// where it is half covered.
#[test]
fn skipped_even_tiles_have_the_same_bits() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut comp = comp(5., false);
    (comp.width, comp.height) = (1200, 800);
    for (i, alpha) in [1., 0.4].into_iter().enumerate() {
        let layer = &mut comp.layers[i];
        layer.content = LayerContent::Solid {
            color: [0.9, 0.4, 0.2, alpha],
            width: 900,
            height: 600,
        };
        layer.transform = DAffine2::from_angle_translation(
            0.2 * i as f64,
            DVec2::new(100. + 60. * i as f64, 90.),
        );
        layer.layer_styles = Some(RenderEffect {
            path: layer.path.child("layer_styles").unwrap(),
            effect: RENDER_ID.into(),
            enabled: true,
            params: vec![
                (100, Value::Bool(true)),
                (106, Value::Float(12.)),
                (108, Value::Float(11.)),
            ],
        });
    }
    let alone = draw(&mut renderer(&gpu, false), &comp);
    crate::blur::WHOLE_COLOR.set(true);
    let whole = draw(&mut renderer(&gpu, false), &comp);
    crate::blur::WHOLE_COLOR.set(false);
    assert!(alone == whole);
}

/// A soft shadow, a colour over the layer, a stroke, some of them or none: the
/// kernels for just these draw the same bits as the one for all styles, in
/// every blend mode of the shadow and the stroke and at any opacity.
#[test]
fn the_light_kernel_draws_the_same() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let shadow = |mode: i64, knockout: bool| {
        vec![
            (100, Value::Bool(true)),
            (101, Value::Int(mode)),
            (102, Value::Color([0.3, 0.1, 0.5, 1.])),
            (106, Value::Float(6.)),
            (108, Value::Float(9.)),
            (110, Value::Bool(knockout)),
        ]
    };
    let color = [
        (700, Value::Bool(true)),
        (702, Value::Color([0.9, 0.7, 0.1, 1.])),
        (703, Value::Float(60.)),
    ];
    const LINEAR_BURN: usize = 8;
    let mut cases = vec![Vec::new(), color.to_vec()];
    for mode in 1..=33 {
        cases.push(shadow(mode, mode % 2 == 0));
    }
    cases.push([shadow(5, true), color.to_vec()].concat());
    // Strokes: in every place and mode, also so wide that the outline is found
    // in an image.
    let stroke = |mode: i64, size: f64| {
        vec![
            (900, Value::Bool(true)),
            (901, Value::Int(mode)),
            (902, Value::Color([0.2, 0.8, 0.4, 1.])),
            (903, Value::Float(size)),
            (904, Value::Float(80.)),
            (905, Value::Int(mode % 3 + 1)),
        ]
    };
    for mode in (1..=33).filter(|mode| *mode != 7) {
        cases.push(stroke(mode, if mode % 2 == 0 { 3. } else { 12. }));
    }
    cases.push([shadow(5, true), stroke(2, 4.)].concat());
    cases.push([color.to_vec(), stroke(1, 5.)].concat());
    cases.push([shadow(5, false), color.to_vec(), stroke(1, 2.)].concat());
    for (i, params) in cases.into_iter().enumerate() {
        for opacity in [1., 0.6] {
            let mut comp = comp(5., false);
            comp.layers[0].opacity = opacity;
            comp.layers[0].layer_styles.as_mut().unwrap().params = params.clone();
            LIGHT.set(Some(0));
            let light = draw(&mut renderer(&gpu, false), &comp);
            // Linear Burn keeps to the one for all.
            let expected = u32::from(i != LINEAR_BURN);
            assert_eq!(LIGHT.replace(None), Some(expected), "case {i}");
            let all = draw(&mut renderer(&gpu, false), &comp);
            LIGHT.set(Some(0));
            let (most, allowed) = apart(&light, &all);
            assert!(most <= allowed, "case {i}, opacity {opacity}: {most}");
        }
    }
}

/// How far apart two pictures are at most, and how far they may be.
fn apart(a: &[[u32; 4]], b: &[[u32; 4]]) -> (f32, f32) {
    let values = a.iter().flatten().zip(b.iter().flatten());
    let most = values
        .map(|(a, b)| (f32::from_bits(*a) - f32::from_bits(*b)).abs())
        .fold(0., f32::max);
    // Other GPUs' compilers may round the last bit another way.
    let allowed = if cfg!(target_os = "macos") {
        0.
    } else {
        1. / 4096.
    };
    (most, allowed)
}

/// Every style as AE sets it up, alone and all together: the kernels for what
/// most styles need draw the same bits as those for all of it.
#[test]
fn the_few_kernels_draw_the_same() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let on = |ids: &[u32]| {
        ids.iter()
            .map(|id| (*id, Value::Bool(true)))
            .collect::<Vec<_>>()
    };
    // Gradient Overlay (800) is not among them.
    let mut cases = [200, 300, 400, 500, 600, 700, 900]
        .map(|id| on(&[id]))
        .to_vec();
    cases.push(on(&[100, 200, 300, 400, 500, 600, 700, 900]));
    cases.push([on(&[900]), vec![(903, Value::Float(20.))]].concat());
    for (i, params) in cases.into_iter().enumerate() {
        for opacity in [1., 0.6] {
            let mut comp = comp(5., false);
            comp.layers[0].opacity = opacity;
            comp.layers[0].layer_styles.as_mut().unwrap().params = params.clone();
            LIGHT.set(None);
            FEW.set(Some(0));
            let few = draw(&mut renderer(&gpu, false), &comp);
            assert_eq!(FEW.replace(None), Some(1), "case {i}");
            let all = draw(&mut renderer(&gpu, false), &comp);
            FEW.set(Some(0));
            LIGHT.set(Some(0));
            let (most, allowed) = apart(&few, &all);
            assert!(most <= allowed, "case {i}, opacity {opacity}: {most}");
        }
    }
}

/// Windows' compiler takes half a minute for some of these kernels, so a package
/// brings them compiled: those of [`super::super::prewarm`]. Styles use no other.
#[test]
fn styles_use_only_kernels_that_are_shipped() {
    let descriptor = bae_gpu::GpuContextDescriptor::default().with_env();
    let Ok(gpu) = bae_gpu::GpuContext::new_headless(descriptor) else {
        return;
    };
    let rt = crate::gpu::runtime(&gpu);
    // Projects of 32 bits a channel need storage of that kind.
    let float = gpu.capabilities().rgba32f_storage && gpu.capabilities().float32_filterable;
    let formats = [WorkFormat::Rgba16Float]
        .into_iter()
        .chain(float.then_some(WorkFormat::Rgba32Float));
    let on = |ids: &[u32]| -> Vec<_> { ids.iter().map(|id| (*id, Value::Bool(true))).collect() };
    let mut cases = [100, 200, 300, 400, 500, 600, 700, 800, 900]
        .map(|id| on(&[id]))
        .to_vec();
    cases.push(on(&[100, 200, 300, 400, 500, 600, 700, 800, 900]));
    cases.push([(100, Value::Bool(true)), (108, Value::Float(40.))].to_vec());
    cases.push([(900, Value::Bool(true)), (903, Value::Float(30.))].to_vec());
    for format in formats {
        super::super::prewarm(&rt, format.texture_format()).unwrap();
        let shipped = rt.compiled();
        // Small, and so large that the blur skips even tiles.
        for size in [40, 900] {
            for params in &cases {
                let mut comp = comp(5., false);
                (comp.width, comp.height) = (size + 100, size + 60);
                comp.layers[0].content = LayerContent::Solid {
                    color: [0.9, 0.4, 0.2, 1.],
                    width: size,
                    height: size,
                };
                comp.layers[0].layer_styles.as_mut().unwrap().params = params.clone();
                let request = RenderRequest {
                    format,
                    depth: if format == WorkFormat::Rgba32Float {
                        BitDepth::Float32
                    } else {
                        BitDepth::Bpc16
                    },
                    ..RenderRequest::full()
                };
                renderer(&gpu, false).render_frame(&comp, &request).unwrap();
                let more: Vec<_> = (rt.compiled().into_iter())
                    .filter(|k| !shipped.contains(k))
                    .collect();
                assert!(more.is_empty(), "{format:?} {params:?} at {size}: {more:?}");
            }
        }
    }
}
