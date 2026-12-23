use std::cell::Cell;

use bae_model::{PrimPath, Value, layer_styles::RENDER_ID};
use bae_render::{
    BlendMode, LayerCache, LayerContent, RenderComp, RenderEffect, RenderLayer, RenderRequest,
    Renderer, RendererConfig,
};
use glam::{DAffine2, DVec2};

thread_local! {
    /// Final passes written into the backdrop (`overwrite`).
    pub(super) static IN_PLACE: Cell<u32> = const { Cell::new(0) };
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
