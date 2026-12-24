//! Smear and Reshape against After Effects 26.2.1: where nine pixels of a layer of 256 by 192
//! come from.
mod common;

use bae_model::{BezierPath, PrimPath, Value};
use bae_render::{EffectParams, IRect, MaskMode, RenderMask};
use common::{F32, Pixels, builtin, context, instance};

const SIZE: IRect = IRect::new(0, 0, 256, 192);

fn mask(name: usize, shape: BezierPath) -> RenderMask {
    RenderMask {
        path: PrimPath::new(&format!("/comps/main/layers/a/masks/m{name}")).unwrap(),
        shape,
        mode: MaskMode::None,
        inverted: false,
        opacity: 1.,
        feather: [0.; 2],
        expansion: 0.,
        linear_falloff: false,
        motion: Vec::new(),
    }
}

/// As After Effects draws them: from the top right corner, from the top.
fn rect(x: f64, y: f64, w: f64, h: f64) -> BezierPath {
    let (w, h) = (w / 2., h / 2.);
    BezierPath {
        vertices: vec![
            [x + w, y - h],
            [x + w, y + h],
            [x - w, y + h],
            [x - w, y - h],
        ],
        in_tangents: vec![[0.; 2]; 4],
        out_tangents: vec![[0.; 2]; 4],
        closed: true,
        feather: Vec::new(),
    }
}

fn oval(x: f64, y: f64, w: f64, h: f64) -> BezierPath {
    let (w, h) = (w / 2., h / 2.);
    let (a, b) = (w * 0.552_284_75, h * 0.552_284_75);
    BezierPath {
        vertices: vec![[x, y - h], [x + w, y], [x, y + h], [x - w, y]],
        in_tangents: vec![[-a, 0.], [0., -b], [a, 0.], [0., b]],
        out_tangents: vec![[a, 0.], [0., b], [-a, 0.], [0., -b]],
        closed: true,
        feather: Vec::new(),
    }
}

fn polygon(vertices: &[[f64; 2]]) -> BezierPath {
    BezierPath {
        vertices: vertices.to_vec(),
        in_tangents: vec![[0.; 2]; vertices.len()],
        out_tangents: vec![[0.; 2]; vertices.len()],
        closed: true,
        feather: Vec::new(),
    }
}

/// `fx` on a picture whose red and green are a pixel's place.
fn places(fx: &str, masks: Vec<BezierPath>, params: Vec<(u32, Value)>) -> Option<Pixels> {
    let gpu = context()?;
    let masks: Vec<_> = masks
        .into_iter()
        .enumerate()
        .map(|(i, m)| mask(i, m))
        .collect();
    let mut params = params;
    for (id, m) in (1..).zip(&masks) {
        params.push((id, Value::PrimRef(m.path.clone())));
    }
    let instance = instance(fx, params);
    let p = EffectParams {
        layer_bounds: SIZE,
        float: true,
        mask_paths: &masks,
        ..EffectParams::new(&instance)
    };
    let picture = Pixels::new(SIZE, |x, y| [x as f32 + 0.5, y as f32 + 0.5, 0., 1.]);
    let image = picture.upload(&gpu, F32);
    let mut target = bae_effects::Standalone::new(gpu.clone(), F32);
    let out = builtin(fx).render(&mut target, &p, &image, SIZE).unwrap();
    target.finish().unwrap();
    Some(Pixels::download(&gpu, &out))
}

/// `[x, y, rotation, scale, percent]` and the elasticity, by the effect's own numbers.
fn controls(
    fx: &str,
    [x, y, turn, scale, percent]: [f64; 5],
    elasticity: i64,
) -> Vec<(u32, Value)> {
    let float = Value::Float;
    match fx {
        "ADBE SCHMEAR" => vec![
            (3, Value::Vec2([x, y])),
            (4, float(turn)),
            (5, float(scale)),
            (6, float(percent)),
            (7, Value::Int(elasticity)),
        ],
        _ => vec![(4, float(percent)), (5, Value::Int(elasticity))],
    }
}

const PLACES: [[i32; 2]; 9] = [
    [60, 96],
    [90, 60],
    [110, 130],
    [128, 40],
    [140, 96],
    [165, 75],
    [185, 110],
    [200, 96],
    [150, 150],
];

#[test]
fn the_layer_goes_where_ae_moves_it() {
    #[rustfmt::skip]
    let from_ae = [
        // smear offset 22, elasticity 1
        ("ADBE SCHMEAR", vec![oval(128.0000, 96.0000, 60.0000, 60.0000), rect(128.0000, 96.0000, 176.0000, 152.0000)], [150.0000, 96.0000, 0.0000, 1.0000, 100.0000], 1, 0.6, [[55.7, 96.5], [80.4, 60.5], [95.4, 130.5], [119.2, 40.5], [118.5, 96.5], [143.4, 75.5], [168.1, 110.5], [193.1, 96.5], [140.5, 150.5]]),
        // smear offset 22, elasticity 9
        ("ADBE SCHMEAR", vec![oval(128.0000, 96.0000, 60.0000, 60.0000), rect(128.0000, 96.0000, 176.0000, 152.0000)], [150.0000, 96.0000, 0.0000, 1.0000, 100.0000], 9, 0.6, [[55.5, 96.5], [80.0, 60.5], [95.2, 130.5], [119.2, 40.5], [118.5, 96.5], [143.5, 75.5], [167.8, 110.5], [193.1, 96.5], [140.7, 150.5]]),
        // smear rotation 30
        ("ADBE SCHMEAR", vec![oval(128.0000, 96.0000, 60.0000, 60.0000), rect(128.0000, 96.0000, 176.0000, 152.0000)], [128.0000, 96.0000, 30.0000, 1.0000, 100.0000], 1, 0.6, [[60.1, 100.0], [82.3, 64.5], [122.2, 135.6], [121.5, 39.5], [139.1, 90.2], [157.0, 64.6], [188.7, 105.0], [201.0, 93.9], [157.6, 149.6]]),
        // smear scale 1.5
        ("ADBE SCHMEAR", vec![oval(128.0000, 96.0000, 60.0000, 60.0000), rect(128.0000, 96.0000, 176.0000, 152.0000)], [128.0000, 96.0000, 0.0000, 1.5000, 100.0000], 1, 0.6, [[64.9, 96.5], [100.0, 70.6], [116.4, 119.0], [128.5, 53.0], [136.3, 96.5], [153.6, 82.2], [175.7, 107.2], [196.8, 96.5], [146.9, 140.3]]),
        // smear square
        ("ADBE SCHMEAR", vec![rect(128.0000, 96.0000, 60.0000, 60.0000), rect(128.0000, 96.0000, 176.0000, 152.0000)], [150.0000, 96.0000, 0.0000, 1.0000, 100.0000], 1, 0.6, [[55.8, 96.5], [79.6, 60.5], [94.6, 130.5], [119.1, 40.5], [118.5, 96.5], [143.5, 75.5], [167.5, 110.5], [193.3, 96.5], [140.6, 150.5]]),
        // smear round boundary
        ("ADBE SCHMEAR", vec![oval(128.0000, 96.0000, 60.0000, 60.0000), oval(128.0000, 96.0000, 170.0000, 150.0000)], [150.0000, 96.0000, 0.0000, 1.0000, 100.0000], 1, 0.6, [[56.9, 96.5], [82.4, 60.5], [96.7, 130.5], [121.3, 40.5], [118.5, 96.5], [143.4, 75.5], [169.1, 110.5], [194.2, 96.5], [143.5, 150.5]]),
        // smear strip 24, el 1
        ("ADBE SCHMEAR", vec![rect(128.0000, 96.0000, 32.0000, 224.0000), rect(128.0000, 96.0000, 176.0000, 224.0000)], [152.0000, 96.0000, 0.0000, 1.0000, 100.0000], 1, 0.6, [[55.2, 96.5], [77.0, 60.5], [91.4, 130.5], [105.5, 40.5], [116.5, 96.5], [142.4, 75.5], [170.3, 110.5], [194.3, 96.5], [126.5, 150.5]]),
        // smear L 30 0, el 1
        ("ADBE SCHMEAR", vec![polygon(&[[80.0000, 42.6667], [133.3333, 42.6667], [133.3333, 64.0000], [96.0000, 64.0000], [96.0000, 135.1111], [80.0000, 135.1111]]), rect(128.0000, 96.0000, 213.3333, 156.4444)], [122.6667, 88.8889, 0.0000, 1.0000, 100.0000], 1, 0.6, [[50.1, 92.1], [72.5, 52.9], [91.1, 122.3], [115.3, 34.9], [122.0, 88.7], [149.1, 68.6], [177.5, 107.0], [194.1, 93.7], [144.9, 148.1]]),
        // smear L x 1.4, el 5
        ("ADBE SCHMEAR", vec![polygon(&[[80.0000, 42.6667], [133.3333, 42.6667], [133.3333, 64.0000], [96.0000, 64.0000], [96.0000, 135.1111], [80.0000, 135.1111]]), rect(128.0000, 96.0000, 213.3333, 156.4444)], [106.6667, 88.8889, 0.0000, 1.4000, 100.0000], 5, 1.2, [[66.9, 87.3], [91.5, 60.3], [108.2, 112.8], [118.7, 46.1], [133.1, 90.5], [154.9, 74.8], [180.8, 108.5], [196.4, 96.1], [148.2, 143.2]]),
        // smear curved boundary, el 7
        ("ADBE SCHMEAR", vec![oval(128.0000, 96.0000, 53.3333, 71.1111), oval(128.0000, 96.0000, 192.0000, 149.3333)], [146.6667, 106.6667, -25.0000, 1.2000, 100.0000], 7, 2.5, [[57.7, 90.5], [89.9, 53.6], [92.7, 108.7], [128.3, 38.4], [126.9, 86.1], [153.5, 78.6], [159.5, 111.6], [191.3, 98.5], [120.3, 135.3]]),
        // reshape ellipse, elasticity 1
        ("ADBE RESHAPE", vec![oval(128.0000, 96.0000, 60.0000, 60.0000), oval(136.0000, 96.0000, 90.0000, 48.0000), rect(128.0000, 96.0000, 176.0000, 152.0000)], [0.0000, 0.0000, 0.0000, 1.0000, 100.0000], 1, 0.6, [[65.0, 96.5], [89.7, 58.0], [107.0, 135.0], [125.4, 37.3], [130.0, 96.6], [151.6, 73.4], [167.5, 110.1], [187.0, 96.4], [146.3, 153.5]]),
        // reshape moved
        ("ADBE RESHAPE", vec![oval(128.0000, 96.0000, 60.0000, 60.0000), oval(150.0000, 96.0000, 60.0000, 60.0000), rect(128.0000, 96.0000, 176.0000, 152.0000)], [0.0000, 0.0000, 0.0000, 1.0000, 100.0000], 1, 0.6, [[54.8, 96.5], [79.5, 60.5], [94.9, 130.5], [118.8, 40.5], [115.0, 96.5], [142.1, 75.5], [167.3, 110.5], [191.5, 96.5], [140.2, 150.5]]),
        // reshape to a square
        ("ADBE RESHAPE", vec![oval(128.0000, 96.0000, 60.0000, 60.0000), rect(128.0000, 96.0000, 60.0000, 60.0000), rect(128.0000, 96.0000, 176.0000, 152.0000)], [0.0000, 0.0000, 0.0000, 1.0000, 100.0000], 1, 2.5, [[61.0, 110.2], [78.4, 73.5], [138.7, 128.2], [109.9, 43.2], [133.8, 87.7], [150.7, 61.1], [186.4, 91.0], [200.7, 88.0], [166.0, 145.9]]),
        // reshape ellipse to star, el 9
        ("ADBE RESHAPE", vec![oval(128.0000, 96.0000, 64.0000, 85.3333), polygon(&[[128.0000, 35.5556], [142.1067, 70.1113], [171.1147, 77.3220], [150.8256, 105.8887], [154.6464, 144.9003], [128.0000, 128.0000], [101.3536, 144.9003], [105.1744, 105.8887], [84.8853, 77.3220], [113.8933, 70.1113]]), rect(128.0000, 96.0000, 213.3333, 156.4444)], [0.0000, 0.0000, 0.0000, 1.0000, 100.0000], 9, 1.2, [[61.5, 98.0], [88.2, 59.9], [112.5, 123.8], [128.9, 54.6], [142.2, 98.6], [157.9, 78.5], [187.5, 109.6], [199.2, 97.7], [146.9, 147.9]]),
    ];
    for (fx, masks, numbers, elasticity, within, ae) in from_ae {
        let Some(out) = places(fx, masks, controls(fx, numbers, elasticity)) else {
            return;
        };
        for ([x, y], ae) in PLACES.into_iter().zip(ae) {
            let got = out.get(x, y);
            let off = (got[0] - ae[0]).hypot(got[1] - ae[1]);
            assert!(
                off < within,
                "{fx} {numbers:?} {elasticity}: {x}, {y} is from {got:?}, not {ae:?}"
            );
        }
    }
}

/// Nothing to do: the picture itself, also without the masks an effect needs.
#[test]
fn without_masks_or_percent_nothing_moves() {
    let (oval, edge) = (oval(128., 96., 60., 60.), rect(128., 96., 176., 152.));
    let go = |percent| controls("ADBE SCHMEAR", [150., 96., 0., 1., percent], 1);
    for (masks, controls) in [
        (vec![oval.clone(), edge], go(0.)),
        (vec![oval], go(100.)),
        (vec![], go(100.)),
    ] {
        let Some(out) = places("ADBE SCHMEAR", masks, controls) else {
            return;
        };
        for [x, y] in PLACES {
            let [r, g, ..] = out.get(x, y);
            assert_eq!([r, g], [x as f32 + 0.5, y as f32 + 0.5]);
        }
    }
}
