//! What a blur that repeats its edges sees on an adjustment layer. AE's Gaussian Blur sees no
//! more than it is asked for: where the layer and its masks are, or what the effect after it
//! needs of that. Fast Box Blur sees all of the comp. The numbers are those of AE 26.2.1 at 32
//! bits (`sampleImage`, a row of a black comp with a white bar from 162 to 202), of a layer of
//! 320 x 180 or the size said.

mod common;

use bae_model::{BezierPath, PrimPath, Value};
use bae_render::{
    BitDepth, LayerContent, MaskMode, RenderComp, RenderEffect, RenderLayer, RenderMask,
    RenderRequest,
};
use common::{Pixels, context, instance};
use glam::{DAffine2, DVec2};

const COLUMNS: [i32; 8] = [120, 140, 150, 157, 166, 176, 190, 200];

fn solid(name: &str, color: [f32; 4], [width, height]: [u32; 2], at: [f64; 2]) -> RenderLayer {
    let path = PrimPath::new(&format!("/comps/main/layers/{name}")).unwrap();
    let content = LayerContent::Solid {
        color,
        width,
        height,
    };
    let mut layer = RenderLayer::new(path, content);
    layer.transform = DAffine2::from_translation(DVec2::from(at));
    layer
}

fn mask(rect: [f64; 4], feather: f32, expansion: f32, mode: MaskMode) -> RenderMask {
    let [x0, y0, x1, y1] = rect;
    let shape = BezierPath {
        closed: true,
        vertices: vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
        in_tangents: vec![[0.0; 2]; 4],
        out_tangents: vec![[0.0; 2]; 4],
        ..Default::default()
    };
    RenderMask {
        path: PrimPath::new(&format!("/comps/main/layers/a/masks/m{x0}")).unwrap(),
        shape,
        mode,
        inverted: false,
        opacity: 1.0,
        feather: [feather; 2],
        expansion,
        linear_falloff: false,
        motion: Vec::new(),
    }
}

fn blur(repeats: bool) -> RenderEffect {
    let params = vec![(1, Value::Float(32.0)), (3, Value::Bool(repeats))];
    instance("ADBE Gaussian Blur 2", params)
}

fn boxes() -> RenderEffect {
    let params = vec![
        (1, Value::Float(12.0)),
        (2, Value::Float(3.0)),
        (4, Value::Bool(true)),
    ];
    instance("ADBE Box Blur2", params)
}

/// How far a value may be from AE's. Where something ends just before the cut, AE's blur is up
/// to 0.038 more beside it than ours, whose values do not depend on how near the cut is.
const FAR: f64 = 0.012;
const NEAR: f64 = 0.04;

/// The bits of a scene, and AE's red in [`COLUMNS`].
struct Case(&'static str, RenderLayer, [f64; 8]);

fn cases() -> Vec<Case> {
    let whole = |effects: Vec<RenderEffect>, masks: Vec<RenderMask>| {
        let mut layer = solid("a", [1.0; 4], [320, 180], [0.0; 2]);
        (layer.effects, layer.masks) = (effects, masks);
        layer
    };
    let wide = |width, effects| {
        let mut layer = solid("a", [1.0; 4], [width, 180], [0.0; 2]);
        layer.effects = effects;
        layer
    };
    let add = |rect, feather| mask(rect, feather, 0.0, MaskMode::Add);
    let box160 = [20.0, 16.0, 160.0, 164.0];
    // What is not under the layer stays: the bar.
    let bar = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    let mut scaled = solid("a", [1.0; 4], [320, 360], [0.0; 2]);
    scaled.transform = DAffine2::from_scale(DVec2::splat(0.5));
    scaled.effects = vec![blur(true)];
    let mut turned = solid("a", [1.0; 4], [160, 160], [0.0; 2]);
    turned.transform = DAffine2::from_translation(DVec2::new(80.0, 90.0))
        * DAffine2::from_angle(30_f64.to_radians())
        * DAffine2::from_translation(DVec2::splat(-80.0));
    turned.effects = vec![blur(true)];
    let near = [-0.0753, 0.1061, 0.4008, 0.6296];
    let and = |a: [f64; 4], b: [f64; 4]| {
        let mut all = [0.0; 8];
        all[..4].copy_from_slice(&a);
        all[4..].copy_from_slice(&b);
        all
    };
    vec![
        Case(
            "all of the comp",
            whole(vec![blur(true)], vec![]),
            and(near, [0.8696, 0.9817, 0.9545, 0.7769]),
        ),
        Case(
            "a mask",
            whole(vec![blur(true)], vec![add(box160, 0.0)]),
            bar,
        ),
        Case(
            "a mask, and edges that are not repeated",
            whole(vec![blur(false)], vec![add(box160, 0.0)]),
            and([-0.0755, 0.1071, 0.4020, 0.6310], [1.0; 4]),
        ),
        Case(
            "a mask with some of the bar",
            whole(vec![blur(true)], vec![add([20.0, 16.0, 180.0, 164.0], 0.0)]),
            and(
                [-0.0761, 0.0997, 0.4034, 0.6378],
                [0.8898, 1.0068, 1.0, 1.0],
            ),
        ),
        Case(
            "a soft mask",
            whole(vec![blur(true)], vec![add(box160, 40.0)]),
            and(
                [-0.0750, 0.0940, 0.2848, 0.3446],
                [0.9559, 0.9977, 1.0005, 1.0],
            ),
        ),
        Case(
            "a mask that is grown",
            whole(
                vec![blur(true)],
                vec![mask(box160, 0.0, 10.0, MaskMode::Add)],
            ),
            and([-0.0801, 0.1234, 0.4287, 0.6666], [0.8991, 1.0, 1.0, 1.0]),
        ),
        Case(
            "two masks",
            whole(
                vec![blur(true)],
                vec![
                    add([20.0, 16.0, 60.0, 164.0], 0.0),
                    add([100.0, 16.0, 170.0, 164.0], 0.0),
                ],
            ),
            and([-0.0801, 0.1234, 0.4287, 0.6666], [0.8991, 1.0, 1.0, 1.0]),
        ),
        Case("half a layer", wide(160, vec![blur(true)]), bar),
        Case(
            "a layer that ends in the bar",
            wide(180, vec![blur(true)]),
            and(
                [-0.0763, 0.0999, 0.4045, 0.6396],
                [0.8922, 1.0030, 1.0, 1.0],
            ),
        ),
        Case("a scaled layer", scaled, bar),
        Case(
            "a turned layer",
            turned,
            and([-0.0752, 0.1034, 0.3996, 0.6289], [0.8722, 1.0, 1.0, 1.0]),
        ),
        Case(
            "boxes",
            wide(160, vec![boxes()]),
            and([0.0, 0.0479, 0.1983, 0.3813], [1.0; 4]),
        ),
        Case(
            "the edges are not repeated after it",
            wide(160, vec![blur(true), blur(false)]),
            and([-0.1056, 0.2667, 0.5029, 0.6692], [1.0; 4]),
        ),
        Case(
            "boxes after it",
            wide(160, vec![blur(true), boxes()]),
            and([-0.0434, 0.1648, 0.4023, 0.5803], [1.0; 4]),
        ),
        Case(
            "boxes before it",
            wide(160, vec![boxes(), blur(true)]),
            and([-0.0456, 0.1653, 0.2940, 0.3587], [1.0; 4]),
        ),
    ]
}

#[test]
fn a_blur_that_repeats_edges_sees_the_adjustment_layer_alone() {
    let Some(gpu) = context() else { return };
    let mut renderer = bae_render::Renderer::new(gpu.clone());
    let mut definitions = bae_model::EffectRegistry::new();
    bae_effects::register(&mut definitions, renderer.effects_mut());
    let mut wrong = Vec::new();
    for Case(what, mut layer, ae) in cases() {
        layer.adjustment = true;
        let mut comp = RenderComp::new(PrimPath::new("/comps/main").unwrap(), 320, 180);
        comp.layers = vec![
            solid("bar", [1.0; 4], [40, 180], [162.0, 0.0]),
            solid("black", [0.0, 0.0, 0.0, 1.0], [320, 180], [0.0; 2]),
        ];
        comp.layers.insert(0, layer);
        let request = RenderRequest {
            depth: BitDepth::Float32,
            ..RenderRequest::full()
        };
        let frame = renderer.render_frame(&comp, &request).unwrap();
        let got = Pixels::download(&gpu, &frame.image);
        // (What AE was asked for lies on the line between two pixels.)
        let red = |x| f64::from(got.get(x, 90)[0]);
        let red = COLUMNS.map(|x| (red(x) + red(x + 1)) / 2.0);
        let near = [
            "a mask with some of the bar",
            "a mask that is grown",
            "two masks",
            "a layer that ends in the bar",
            "boxes before it",
        ];
        let off = if near.contains(&what) { NEAR } else { FAR };
        println!("{what}: {red:.4?}");
        for ((x, got), ae) in COLUMNS.iter().zip(red).zip(ae) {
            if (got - ae).abs() > off {
                wrong.push(format!("{what}: {got:.4} at {x}, AE {ae}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
