//! Layers that read the backdrop where they draw, or from copies in shared
//! passes (when nothing drawn before them in the pass touches their bounds),
//! against a copy and a pass per such layer: the same bits, in every order, with track mattes and
//! adjustment layers between them.

use std::sync::Arc;

use bae_model::{EffectDef, PrimPath};
use glam::{DAffine2, DVec2};

use super::Backdrops;
use crate::gpu::{MODE_PIPELINES, MODE_PIPELINES_LATE, MODES_DRAWN, ModePipelines, Shared};
use crate::{
    BitDepth, BlendMode, Effect, EffectParams, EncodeContext, GpuImage, IRect, LayerContent,
    RenderComp, RenderEffect, RenderError, RenderLayer, RenderPurpose, RenderRequest, Renderer,
    RendererConfig, TrackMatte, TrackMatteMode, WorkFormat,
};

thread_local! {
    /// 32 bits per channel instead of 8.
    static FLOAT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static PURPOSE: std::cell::Cell<RenderPurpose> =
        const { std::cell::Cell::new(RenderPurpose::Preview) };
}

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

/// A `size` solid at `at` (comp pixels) in `mode`, 80 % opaque.
fn solid(
    name: &str,
    color: [f32; 4],
    size: [u32; 2],
    at: [f64; 2],
    mode: BlendMode,
) -> RenderLayer {
    let mut l = RenderLayer::new(
        p(&format!("/comps/main/layers/{name}")),
        LayerContent::Solid {
            color,
            width: size[0],
            height: size[1],
        },
    );
    l.transform = DAffine2::from_translation(DVec2::new(at[0], at[1]));
    l.blend_mode = mode;
    l.opacity = 0.8;
    l
}

/// A comp of `layers`, given bottom first, over a grey background.
fn comp(mut layers: Vec<RenderLayer>) -> RenderComp {
    let mut comp = RenderComp::new(p("/comps/main"), 160, 120);
    let mut ground = solid(
        "ground",
        [0.4, 0.55, 0.7, 1.0],
        [160, 120],
        [0.0, 0.0],
        BlendMode::Normal,
    );
    ground.opacity = 1.0;
    layers.insert(0, ground);
    layers.reverse();
    comp.layers = layers;
    comp
}

/// A pass-through effect (an adjustment layer that splits the composite).
struct Copy(EffectDef);

impl Effect for Copy {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn render(
        &self,
        _ctx: &mut EncodeContext<'_>,
        _params: &EffectParams<'_>,
        input: &GpuImage,
        _roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        Ok(input.clone())
    }
}

/// Renders `comp` with its layers reading the backdrop in this `way`: the
/// pixels and the pass count.
fn render(
    gpu: &Arc<bae_gpu::GpuContext>,
    comp: &RenderComp,
    way: Backdrops,
) -> (Vec<[f32; 4]>, usize) {
    super::BACKDROPS.with(|c| c.set(way));
    let mut r = Renderer::with_config(
        gpu.clone(),
        RendererConfig {
            frame_cache_bytes: 0,
            layer_cache: false,
            ..Default::default()
        },
    );
    r.effects_mut().register(Arc::new(Copy(EffectDef {
        match_name: "test.copy".into(),
        name: "Copy".into(),
        category: String::new(),
        plugin: None,
        params: Vec::new(),
        thread_safe: true,
        gpu: true,
    })));
    let mut request = RenderRequest {
        purpose: PURPOSE.with(std::cell::Cell::get),
        ..Default::default()
    };
    if FLOAT.with(std::cell::Cell::get) {
        (request.depth, request.format) = (BitDepth::Float32, WorkFormat::Rgba32Float);
    }
    let frame = r.render_frame(comp, &request).unwrap();
    super::BACKDROPS.with(|c| c.set(Backdrops::InPlace));
    let pixels = crate::testing::read_pixels(gpu, &frame.image).unwrap();
    (pixels, frame.stats.passes)
}

/// Renders `comp` with layers reading the backdrop where they draw, from
/// copies in shared passes, and from a copy and a pass each; asserts the same
/// bits and returns the pass counts of the copies (`None` without a GPU).
fn compare(comp: &RenderComp, what: &str) -> Option<(usize, usize)> {
    let gpu = bae_gpu::testing::shared_context()?;
    let render = |way| {
        let (pixels, passes) = render(&gpu, comp, way);
        let bits: Vec<[u32; 4]> = pixels.iter().map(|p| p.map(f32::to_bits)).collect();
        (bits, passes)
    };
    let (in_place, in_place_passes) = render(Backdrops::InPlace);
    let (shared, shared_passes) = render(Backdrops::Shared);
    let (split, split_passes) = render(Backdrops::Split);
    assert!(in_place == shared, "{what}: in place differs from copies");
    assert!(in_place_passes <= shared_passes, "{what}");
    assert!(
        shared == split,
        "{what}: shared passes differ from one pass per layer"
    );
    Some((shared_passes, split_passes))
}

/// A pre-comp of two solids, one see-through.
fn inner() -> Arc<RenderComp> {
    let mut inner = RenderComp::new(p("/comps/inner"), 60, 50);
    inner.layers = vec![
        solid(
            "i1",
            [0.9, 0.3, 0.55, 1.0],
            [30, 30],
            [5.0, 5.0],
            BlendMode::Normal,
        ),
        solid(
            "i2",
            [0.2, 0.7, 0.35, 0.6],
            [30, 30],
            [25.0, 15.0],
            BlendMode::Normal,
        ),
    ];
    Arc::new(inner)
}

/// The pipelines for one blend mode draw what the ones for any do, but for the
/// last bit of the arithmetic, which a half float cuts off almost everywhere:
/// solids and images, preserving transparency, over what is see-through, of 8
/// bits (clamped) and 32.
#[test]
fn a_pipeline_of_one_mode_draws_the_same() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    if !Shared::uses_modes(&gpu) {
        return;
    }
    let mut took = std::time::Duration::ZERO;
    for mode in BlendMode::ALL {
        let image = |name: &str, x: f64, preserve| {
            let mut l = RenderLayer::new(
                p(&format!("/comps/main/layers/{name}")),
                LayerContent::Comp(inner()),
            );
            l.transform = DAffine2::from_translation(DVec2::new(x, 60.0))
                * DAffine2::from_scale_angle_translation(DVec2::splat(1.2), 0.2, DVec2::ZERO);
            l.blend_mode = mode;
            l.opacity = 0.7;
            l.preserve_transparency = preserve;
            l
        };
        let color = [0.8, 0.35, 0.15, 0.75];
        let mut comp = comp(vec![
            image("i", 5.0, false),
            solid("s", color, [90, 50], [30.0, 10.0], mode),
            image("j", 90.0, true),
        ]);
        comp.layers.last_mut().unwrap().opacity = 0.6;
        comp.layers.last_mut().unwrap().transform =
            DAffine2::from_translation(DVec2::new(-45.0, -20.0));
        for float in [false, true] {
            FLOAT.with(|f| f.set(float));
            let render = |pipelines| {
                MODE_PIPELINES.with(|c| c.set(pipelines));
                let (pixels, _) = render(&gpu, &comp, Backdrops::InPlace);
                MODE_PIPELINES.with(|c| c.set(ModePipelines::Compiled));
                pixels
            };
            let any = render(ModePipelines::Never);
            let start = std::time::Instant::now();
            let one = render(ModePipelines::Always);
            took += start.elapsed();
            FLOAT.with(|f| f.set(false));
            let most = (one.iter().zip(&any))
                .flat_map(|(a, b)| (0..4).map(move |k| (a[k] - b[k]).abs()))
                .fold(0f32, f32::max);
            // The last bit of a half float below 1, and a few of a float's.
            let last = if float { 1e-6 } else { 1.0 / 2048.0 };
            assert!(most <= last, "{mode:?}, float {float}: {most:e}");
        }
    }
    println!("compiled and drawn in {took:.1?}");
}

/// A final render waits for the pipelines of one mode, so that it is the same
/// every time: the ones for any draw most of these pixels differently.
#[test]
fn a_final_render_waits_for_the_pipelines_of_its_modes() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    if !Shared::uses_modes(&gpu) {
        return;
    }
    let layers = (0..40u32).map(|i| {
        let color = [(i % 7) as f32 / 7.0, (i % 5) as f32 / 5.0, 0.4, 0.6];
        let at = [f64::from(i * 13 % 90), f64::from(i * 7 % 60)];
        solid(
            &format!("l{i}"),
            color,
            [60, 50],
            at,
            BlendMode::LinearLight,
        )
    });
    let comp = comp(layers.collect());
    let bits = |pipelines, purpose| {
        FLOAT.with(|f| f.set(true));
        PURPOSE.with(|p| p.set(purpose));
        MODE_PIPELINES.with(|c| c.set(pipelines));
        let (pixels, _) = render(&gpu, &comp, Backdrops::InPlace);
        MODE_PIPELINES.with(|c| c.set(ModePipelines::Compiled));
        PURPOSE.with(|p| p.set(RenderPurpose::Preview));
        FLOAT.with(|f| f.set(false));
        let bits = pixels.iter().map(|p| p.map(f32::to_bits));
        bits.collect::<Vec<_>>()
    };
    let first = bits(ModePipelines::Compiled, RenderPurpose::Final);
    let again = bits(ModePipelines::Compiled, RenderPurpose::Final);
    assert!(first == again);
    assert!(first == bits(ModePipelines::Always, RenderPurpose::Preview));
}

/// A preview has the pipelines of its modes once they are compiled: when that is
/// in the middle of a frame, this one goes on without them, whichever of its
/// parts it draws. Else those after it would differ in the last bit.
#[test]
fn a_frame_in_parts_keeps_to_the_pipelines_it_began_with() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    if !Shared::uses_modes(&gpu) {
        return;
    }
    let layers = (0..24u32).map(|i| {
        let at = [f64::from(i * 13 % 90), f64::from(i * 7 % 60)];
        let color = [(i % 7) as f32 / 7.0, (i % 5) as f32 / 5.0, 0.4, 0.6];
        let name = format!("l{i}");
        if i % 4 < 3 {
            return solid(&name, color, [60, 50], at, BlendMode::LinearLight);
        }
        // An image: what makes a part.
        let mut l = solid(&name, color, [60, 50], at, BlendMode::Normal);
        l.content = LayerContent::Comp(inner());
        l
    });
    let comp = comp(layers.collect());
    // What it draws, and with which pipelines each time one is asked for.
    let drawn = |pipelines, late| {
        FLOAT.with(|f| f.set(true));
        MODE_PIPELINES.with(|c| c.set(pipelines));
        MODE_PIPELINES_LATE.set(late);
        MODES_DRAWN.take();
        let (pixels, _) =
            crate::testing::with_frame_budget(0, || render(&gpu, &comp, Backdrops::InPlace));
        MODE_PIPELINES_LATE.set(0);
        MODE_PIPELINES.with(|c| c.set(ModePipelines::Compiled));
        FLOAT.with(|f| f.set(false));
        let bits: Vec<_> = pixels.iter().map(|p| p.map(f32::to_bits)).collect();
        (bits, MODES_DRAWN.take())
    };
    let (without, asked) = drawn(ModePipelines::Never, 0);
    let parts = crate::testing::last_frame_plan().parts;
    assert!(parts > 3, "{parts} parts");
    assert!(asked.len() > 3 && asked.iter().all(|&(_, one)| !one));
    let (_, with) = drawn(ModePipelines::Always, 0);
    assert!(with.len() > 3 && with.iter().all(|&(_, one)| one));
    for late in [1, 2, 9] {
        // (On some GPUs both draw the same bits: those do not tell which it was.)
        let (bits, with) = drawn(ModePipelines::Always, late);
        assert!(with.iter().all(|&(_, one)| !one), "{late}: {with:?}");
        assert!(bits == without, "{late}");
    }
}

/// Pre-comps, which have a shader of their own where they read the backdrop as
/// they draw: every mode, preserving transparency, and enlarged and turned.
#[test]
fn images_blend_in_place_as_over_a_copy() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let inner = inner();
    let image = |mode, transform| {
        let content = LayerContent::Comp(inner.clone());
        let mut l = RenderLayer::new(p("/comps/main/layers/image"), content);
        l.transform = transform;
        l.blend_mode = mode;
        l.opacity = 0.7;
        l
    };
    let at = DAffine2::from_translation(DVec2::new(40.0, 30.0));
    let mut cases: Vec<_> = BlendMode::ALL.map(|m| (image(m, at), false)).into();
    cases.push((image(BlendMode::Multiply, at), true));
    cases.push((image(BlendMode::Add, at), true));
    let turned = at * DAffine2::from_scale_angle_translation(DVec2::splat(1.3), 0.3, DVec2::ZERO);
    cases.push((image(BlendMode::Overlay, turned), false));
    cases.push((image(BlendMode::Luminosity, turned), false));
    for (mut layer, preserve) in cases {
        layer.preserve_transparency = preserve;
        let what = format!("{:?}, preserve {preserve}", layer.blend_mode);
        let mut comp = comp(vec![layer]);
        // The ground ends inside the image.
        comp.layers.last_mut().unwrap().transform =
            DAffine2::from_translation(DVec2::new(-90.0, 0.0));
        let (got, _) = render(&gpu, &comp, Backdrops::InPlace);
        let (want, _) = render(&gpu, &comp, Backdrops::Shared);
        let off = got
            .iter()
            .zip(&want)
            .flat_map(|(a, b)| a.iter().zip(b).map(|(a, b)| (a - b).abs()));
        let off = off.fold(0.0, f32::max);
        assert!(off <= 1.0 / 255.0, "{what}: {off}");
    }
}

const MODES: [BlendMode; 8] = [
    BlendMode::Multiply,
    BlendMode::Normal,
    BlendMode::Overlay,
    BlendMode::Difference,
    BlendMode::Add,
    BlendMode::SoftLight,
    BlendMode::ColorBurn,
    BlendMode::HardLight,
];

/// Six layers apart on a grid and four over them, in several orders.
#[test]
fn layers_reading_the_backdrop_share_passes_in_any_order() {
    let layers: Vec<RenderLayer> = (0..10)
        .map(|i| {
            let (at, size) = if i < 6 {
                // Apart: a 3 × 2 grid of 40 × 40 with gaps.
                (
                    [10.0 + (i % 3) as f64 * 50.0, 10.0 + (i / 3) as f64 * 55.0],
                    [40, 40],
                )
            } else {
                // Over two or three of the others.
                (
                    [25.0 + (i - 6) as f64 * 27.0, 30.0 + (i % 2) as f64 * 20.0],
                    [60, 45],
                )
            };
            let t = i as f32 / 10.0;
            solid(
                &format!("l{i}"),
                [0.9 - t * 0.5, 0.2 + t * 0.6, 0.5 + t * 0.3, 0.6 + t * 0.4],
                size,
                at,
                MODES[i % MODES.len()],
            )
        })
        .collect();
    let orders: [(&str, Vec<usize>); 5] = [
        ("as built", (0..10).collect()),
        ("reversed", (0..10).rev().collect()),
        ("overlapping first", (6..10).chain(0..6).collect()),
        ("interleaved", vec![0, 6, 1, 7, 2, 8, 3, 9, 4, 5]),
        ("rotated", (0..10).map(|i| (i + 3) % 10).collect()),
    ];
    for (what, order) in orders {
        let ordered = order.iter().map(|&i| layers[i].clone()).collect();
        compare(&comp(ordered), what);
    }
    // Apart only: one pass shared by all six.
    if let Some((shared, split)) = compare(&comp(layers[..6].to_vec()), "apart") {
        assert!(shared < split, "{shared} passes, {split} one per layer");
    }
}

/// A layer drawn later in a shared pass over the backdrop an earlier one
/// read, and one reading the backdrop over it (which starts a new pass).
#[test]
fn later_layers_over_a_read_backdrop() {
    let layers = vec![
        solid(
            "a",
            [0.9, 0.3, 0.2, 0.9],
            [40, 40],
            [10.0, 10.0],
            BlendMode::Multiply,
        ),
        // Normal, over a's region, in the same pass after it.
        solid(
            "b",
            [0.2, 0.8, 0.3, 0.7],
            [40, 40],
            [25.0, 25.0],
            BlendMode::Normal,
        ),
        // Apart: shares the pass.
        solid(
            "c",
            [0.3, 0.3, 0.9, 0.8],
            [40, 40],
            [100.0, 10.0],
            BlendMode::Multiply,
        ),
        // Reads the backdrop over b: a new pass.
        solid(
            "d",
            [0.8, 0.8, 0.2, 0.9],
            [40, 40],
            [40.0, 40.0],
            BlendMode::Difference,
        ),
        // Apart from everything since d: shares d's pass.
        solid(
            "e",
            [0.6, 0.2, 0.8, 0.8],
            [30, 30],
            [110.0, 70.0],
            BlendMode::Overlay,
        ),
    ];
    if let Some((shared, split)) = compare(&comp(layers), "over a read backdrop") {
        assert!(shared < split, "{shared} passes, {split} one per layer");
    }
}

/// A track-matted layer and an adjustment layer between layers reading the
/// backdrop.
#[test]
fn track_mattes_and_adjustment_layers_between_them() {
    let mut matte = solid(
        "matte",
        [1.0, 1.0, 1.0, 1.0],
        [30, 50],
        [60.0, 10.0],
        BlendMode::Normal,
    );
    matte.visible = false;
    let mut adjust = RenderLayer::new(p("/comps/main/layers/adjust"), LayerContent::None);
    adjust.adjustment = true;
    adjust.effects.push(RenderEffect {
        path: p("/comps/main/layers/adjust/effects/fx"),
        effect: "test.copy".into(),
        enabled: true,
        params: Vec::new(),
    });
    // Bottom first; the matte sits right above the layer it mattes.
    let mut layers = vec![
        solid(
            "x",
            [0.9, 0.4, 0.2, 0.9],
            [40, 40],
            [10.0, 10.0],
            BlendMode::Multiply,
        ),
        solid(
            "y",
            [0.2, 0.7, 0.9, 0.9],
            [40, 60],
            [55.0, 5.0],
            BlendMode::Overlay,
        ),
        matte,
        solid(
            "z",
            [0.5, 0.9, 0.3, 0.8],
            [30, 30],
            [110.0, 10.0],
            BlendMode::Difference,
        ),
        adjust,
        solid(
            "u",
            [0.7, 0.2, 0.6, 0.8],
            [40, 40],
            [20.0, 60.0],
            BlendMode::Multiply,
        ),
        solid(
            "v",
            [0.3, 0.6, 0.2, 0.8],
            [40, 40],
            [30.0, 20.0],
            BlendMode::ColorBurn,
        ),
        solid(
            "w",
            [0.9, 0.9, 0.5, 0.8],
            [40, 40],
            [110.0, 70.0],
            BlendMode::HardLight,
        ),
    ];
    // Top first (after the background is added below x): the matte is at
    // index 5, right above y at 6.
    layers[1].track_matte = Some(TrackMatte {
        layer: 5,
        mode: TrackMatteMode::Alpha,
    });
    compare(&comp(layers), "track matte and adjustment layer");
}
