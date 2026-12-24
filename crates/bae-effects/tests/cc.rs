//! CC effects against what AE 26.2's own plug-ins draw. The ones that move the
//! picture are rendered on a picture that holds its own coordinates.
mod common;
use bae_model::{ParamKind, Value};
use bae_render::IRect;
use common::*;

const SIZE: (i32, i32) = (480, 270);
const POINTS: [(i32, i32); 5] = [(100, 70), (210, 100), (250, 160), (330, 60), (290, 210)];
/// Nothing is drawn there.
const OUT: Option<(f32, f32)> = None;
/// On an edge or nearly edge-on, where the plug-ins' own smoothing shows: not
/// compared.
const EDGE: Option<(f32, f32)> = Some((f32::NAN, f32::NAN));

fn at(x: f32, y: f32) -> Option<(f32, f32)> {
    Some((x, y))
}

fn check(name: &str, params: &[(u32, Value)], want: [Option<(f32, f32)>; 5]) {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(SIZE.0 as u32, SIZE.1 as u32);
    let input = Pixels::new(rect, |x, y| [x as f32 + 0.5, y as f32 + 0.5, 0., 1.]);
    let got = run(&gpu, F32, builtin(name), params.to_vec(), &input, rect, 1.);
    for ((x, y), want) in POINTS.into_iter().zip(want) {
        let c = got.get(x, y);
        match want {
            None => assert_eq!(c[3], 0., "{name} {params:?} at {x}, {y}: {c:?}"),
            Some((u, _)) if u.is_nan() => {}
            Some((u, v)) => assert!(
                (c[0] - u).abs() < 1. && (c[1] - v).abs() < 1. && c[3] > 0.99,
                "{name} {params:?} at {x}, {y}: {c:?}, AE {u}, {v}"
            ),
        }
    }
}

fn f(id: u32, v: f64) -> (u32, Value) {
    (id, Value::Float(v))
}
fn p(id: u32, x: f64, y: f64) -> (u32, Value) {
    (id, Value::Vec2([x, y]))
}
fn i(id: u32, v: i64) -> (u32, Value) {
    (id, Value::Int(v))
}
fn b(id: u32, v: bool) -> (u32, Value) {
    (id, Value::Bool(v))
}

/// CC Light Burst 2.5 with its light in the middle of `input` (641 × 361): red and
/// alpha at `x`, `y`.
fn burst(input: &Pixels, length: f64, kind: i64, more: &[(u32, Value)]) -> Option<Pixels> {
    let gpu = context()?;
    let mut params = vec![p(1, 320., 180.), f(2, 100.), f(3, length), i(4, kind)];
    params.extend_from_slice(more);
    let fx = builtin("CC Light Burst 2.5");
    Some(run(&gpu, F32, fx, params, input, input.rect, 1.))
}

#[test]
fn light_burst_draws_what_ae_does() {
    let rect = IRect::from_size(641, 361);
    let dot = Pixels::new(rect, |x, y| {
        let v = f32::from(u8::from((x, y) == (420, 120)));
        [v, v, v, 1.]
    });
    let white = Pixels::new(rect, |_, _| [1.; 4]);
    // What the dot leaves at four places of its ray; an even picture's red at two
    // places, and alpha at the second (After Effects 26.2.1's plug-in, 32 bpc).
    for (length, kind, along, even, alpha) in [
        (50., 1, [0., 0.058, 0.0337, 0.0287], [1.2756, 1.143], 1.),
        (-50., 1, [0.0523, 0.058, 0., 0.], [1.2756, 0.1629], 0.1425),
        (50., 2, [0., 0.1109, 0.0408, 0.0187], [1.2756, 1.143], 1.),
        (
            50.,
            3,
            [0.0523, 0.058, 0.0337, 0.],
            [1.2756, 0.7179],
            0.6281,
        ),
        (100., 1, [0., 0.0315, 0.0153, 0.0257], [1.3535, 1.1615], 1.),
    ] {
        let Some(got) = burst(&dot, length, kind, &[]) else {
            return;
        };
        for ((x, y), want) in [(410, 126), (420, 120), (430, 114), (440, 108)]
            .into_iter()
            .zip(along)
        {
            // (Two passes leave a single pixel softer.)
            if length == 100. {
                break;
            }
            let red = got.get(x, y)[0];
            assert!(
                (red - want).abs() < 0.001,
                "{length} {kind}: {red}, AE {want}"
            );
        }
        let got = burst(&white, length, kind, &[]).unwrap();
        let (near, far) = (got.get(420, 120), got.get(630, 180));
        for (red, want) in [(near[0], even[0]), (far[0], even[1]), (far[3], alpha)] {
            assert!(
                (red - want).abs() < 0.002,
                "{length} {kind}: {red}, AE {want}"
            );
        }
    }
    // Set Color: its color as bright as the light. Halo Alpha: nothing of what is
    // opaque, all of what is half transparent.
    let blue = (7, Value::Color([0.2, 0.4, 1., 1.]));
    let got = burst(&white, 50., 1, &[b(6, true), blue]).unwrap();
    let c = got.get(420, 120);
    assert!((c[0] - 0.2551).abs() < 0.002 && (c[2] - 1.2756).abs() < 0.002);
    assert_eq!(
        burst(&white, 50., 1, &[b(5, true)]).unwrap().get(420, 120),
        [0.; 4]
    );
    let half = Pixels::new(rect, |_, _| [0.5; 4]);
    let c = burst(&half, 50., 1, &[b(5, true)]).unwrap().get(420, 120);
    assert!((c[0] - 1.2756).abs() < 0.002 && (c[3] - 1.).abs() < 0.002);
}

/// Long rays go in two passes: a ramp's average is what it is in the middle of the way.
#[test]
fn a_long_light_burst_is_as_a_short_one() {
    let Some(gpu) = context() else { return };
    let (width, height) = (1281, 721);
    let rect = IRect::from_size(width, height);
    let ramp = Pixels::new(rect, |x, y| [x as f32 / 1280., y as f32 / 720., 0., 1.]);
    let fx = builtin("CC Light Burst 2.5");
    for (length, kind) in [(50., 1), (100., 1), (100., 2), (100., 3), (60., 2)] {
        let params = vec![p(1, 200., 100.), f(2, 0.), f(3, length), i(4, kind)];
        let got = run(&gpu, F32, fx, params, &ramp, rect, 1.);
        for (x, y) in [(1200, 600), (700, 500), (300, 700), (210, 105)] {
            // (From there a ray leaves the picture.)
            if kind == 3 && (x == 1200 || y == 700) {
                continue;
            }
            let [dx, dy] = [x - 200, y - 100].map(|d| d as f32);
            let span = length as f32 / 200.;
            let count = (0.71 * dx.hypot(dy) * span).floor() + 2.;
            let mean = match kind {
                1 => 1. - span * 0.5 * (count - 1.) / count,
                2 => 1. - span * (count - 1.) / (3. * count),
                _ => 1. + span * 0.5 / count,
            };
            let want = [(200. + dx * mean) / 1280., (100. + dy * mean) / 720.];
            let c = got.get(x, y);
            for k in 0..2 {
                let off = (c[k] - want[k]).abs();
                assert!(off < 0.0015, "{length} {kind} at {x}, {y}: {c:?}, {want:?}");
            }
        }
    }
}

#[test]
fn plastic_leaves_out_what_its_cuts_say() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(501, 20);
    let ramp = Pixels::new(rect, |x, _| {
        let v = x as f32 / 500.;
        [v, v, v, 1.]
    });
    let draw = |params: Vec<(u32, Value)>| {
        let mut all = vec![f(4, 0.)];
        all.extend(params);
        run(&gpu, F32, builtin("CC Plastic"), all, &ramp, rect, 1.)
    };
    // Where Cut Min and Cut Max fall between two pixels their edge is as wide as one;
    // which of the two is larger does not matter.
    for cuts in [[f(6, 30.05), f(7, 60.05)], [f(6, 60.05), f(7, 30.05)]] {
        let got = draw(cuts.to_vec());
        for (x, want) in [
            (100, 0.),
            (150, 0.),
            (151, 0.75),
            (152, 1.),
            (300, 1.),
            (301, 0.25),
            (302, 0.),
        ] {
            let alpha = got.get(x, 10)[3];
            assert!((alpha - want).abs() < 0.02, "at {x}: {alpha}, AE {want}");
        }
        // The surface is steep where it begins.
        let (plain, cut) = (draw(vec![]).get(156, 10)[0], got.get(156, 10)[0]);
        assert!((cut / plain - 0.982).abs() < 0.01, "{cut} {plain}");
    }
    // AE Lights in a comp without any: the effect's own light.
    let (own, none) = (draw(vec![]), draw(vec![i(26, 2)]));
    assert_eq!(own.get(250, 10), none.get(250, 10));
}

#[test]
fn lens_and_smear_read_where_ae_does() {
    check(
        "CC Lens",
        &[p(1, 150., 100.), f(2, 70.), f(3, -150.)],
        [at(93.5, 66.5), at(219.5, 100.5), at(305.4, 193.4), OUT, OUT],
    );
    let smear = |tip| {
        [
            p(1, 200., 150.),
            p(2, 260., 90.),
            f(3, 120.),
            f(4, 90.),
            i(5, tip),
        ]
    };
    check(
        "CC Smear",
        &smear(1),
        [
            at(100.5, 70.5),
            at(167.9, 142.9),
            at(223.9, 186.9),
            at(310.8, 80.0),
            at(290.4, 210.4),
        ],
    );
    check(
        "CC Smear",
        &smear(3),
        [
            at(100.5, 70.5),
            at(193.9, 116.9),
            at(245.9, 164.9),
            at(328.4, 62.5),
            at(290.4, 210.4),
        ],
    );
}

#[test]
fn hexagons_fold_as_in_ae() {
    check(
        "CS HexTile",
        &[i(1, 1), f(2, 50.), p(3, 240., 135.), f(5, 20.), f(6, 50.)],
        [
            at(193.5, 97.4),
            at(195.7, 83.2),
            at(255.7, 173.2),
            EDGE,
            at(251.2, 171.5),
        ],
    );
    check(
        "CS HexTile",
        &[i(1, 2), f(2, 35.), p(3, 200., 120.), f(5, -70.), f(6, -30.)],
        [
            at(261.6, 136.3),
            at(218.9, 126.5),
            at(206.7, 112.7),
            EDGE,
            at(185.3, 95.1),
        ],
    );
    check(
        "CS HexTile",
        &[
            i(1, 3),
            f(2, 70.),
            p(3, 200., 120.),
            b(4, true),
            f(5, 40.),
            f(6, 30.),
        ],
        [
            at(192.1, 79.1),
            at(230.5, 87.3),
            at(221.6, 107.2),
            at(255.0, 80.8),
            at(264.8, 116.8),
        ],
    );
}

#[test]
fn every_kaleidoscope_mirrors_as_in_ae() {
    let want = [
        [
            (179.7, 111.1),
            (184.9, 133.0),
            (206.7, 127.8),
            (178.5, 125.2),
            (163.2, 138.0),
        ],
        [
            (171.9, 140.4),
            (190.2, 117.8),
            (212.5, 120.4),
            (177.9, 127.7),
            (171.0, 108.8),
        ],
        [
            (175.4, 120.5),
            (195.5, 110.5),
            (220.4, 115.5),
            (185.4, 110.5),
            (180.5, 95.5),
        ],
        [
            (230.4, 81.9),
            (207.8, 100.3),
            (229.6, 113.5),
            (217.6, 87.9),
            (205.2, 78.0),
        ],
        [
            (250.3, 85.5),
            (223.5, 102.0),
            (238.8, 114.9),
            (236.4, 86.7),
            (201.8, 96.8),
        ],
        [
            (267.9, 95.6),
            (245.6, 97.0),
            (246.8, 119.2),
            (254.1, 92.0),
            (251.2, 76.5),
        ],
        [
            (287.8, 150.6),
            (259.7, 104.8),
            (253.1, 126.3),
            (279.8, 162.2),
            (287.3, 176.0),
        ],
        [
            (291.3, 110.6),
            (270.0, 117.0),
            (256.6, 134.9),
            (279.8, 118.7),
            (276.3, 138.3),
        ],
        [
            (287.8, 150.6),
            (271.9, 160.3),
            (256.9, 144.2),
            (281.5, 157.7),
            (290.2, 170.9),
        ],
    ];
    for (mode, want) in (1..).zip(want) {
        let turn = 20. * mode as f64 - 60.;
        check(
            "CC Kaleida",
            &[p(1, 230., 140.), f(2, 25.), i(3, mode), f(4, turn)],
            want.map(Some),
        );
    }
}

#[test]
fn bends_splits_and_tiles_read_where_ae_does() {
    check(
        "CC Bender",
        &[f(1, 50.), i(2, 1), p(4, 200., 60.), p(5, 260., 210.)],
        [
            at(14.5, 104.9),
            at(175.0, 114.5),
            at(244.4, 162.9),
            at(298.8, 73.0),
            at(290.4, 210.4),
        ],
    );
    check(
        "CC Bender",
        &[f(1, -90.), b(3, true), p(4, 200., 90.), p(5, 320., 210.)],
        [
            OUT,
            at(255.9, 55.0),
            at(263.9, 146.9),
            at(348.7, 42.0),
            at(291.3, 209.5),
        ],
    );
    check(
        "CC Split 2",
        &[p(1, 180., 60.), p(2, 300., 190.), f(3, 50.), f(4, 90.)],
        [at(100.5, 70.5), OUT, OUT, at(312.9, 76.5), at(290.4, 210.4)],
    );
    check(
        "CC Griddler",
        &[f(1, 60.), f(2, 60.), f(4, 30.)],
        [
            at(91.5, 68.0),
            at(203.4, 99.5),
            at(252.4, 150.8),
            OUT,
            at(281.7, 211.3),
        ],
    );
    check(
        "CC Griddler",
        &[f(1, 150.), f(2, 150.), f(3, 25.), f(4, 50.)],
        [
            at(103.9, 69.5),
            at(244.9, 96.4),
            at(257.8, 140.9),
            at(314.8, 53.0),
            at(264.8, 180.9),
        ],
    );
    check(
        "CC Griddler",
        &[f(1, 150.), f(2, 80.), f(3, 25.), f(4, -20.), b(5, false)],
        [
            at(100.5, 70.5),
            at(213.9, 93.5),
            at(240.9, 169.4),
            at(323.9, 68.5),
            at(295.8, 203.4),
        ],
    );
    check(
        "CC Bend It",
        &[
            f(1, 30.),
            p(2, 240., 150.),
            p(3, 240., 50.),
            i(4, 4),
            i(5, 1),
        ],
        [OUT, OUT, at(249.4, 139.5), OUT, at(264.4, 63.5)],
    );
    check(
        "CC Bend It",
        &[f(1, -60.), p(2, 150., 200.), p(3, 330., 120.)],
        [OUT, at(263.4, 147.4), at(244.4, 211.5), OUT, OUT],
    );
}

/// Light over a half-gray layer that is half there: what its plug-in draws.
#[test]
fn light_and_vignette_shade_as_in_ae() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(SIZE.0 as u32, SIZE.1 as u32);
    let input = Pixels::new(rect, |_, _| [0.25, 0.125, 0.375, 0.5]);
    let look = |name: &str, params: Vec<(u32, Value)>, x: i32, y: i32, want: [f32; 4]| {
        let c = run(&gpu, F32, builtin(name), params, &input, rect, 1.).get(x, y);
        let c = [c[0], c[1], c[2], c[3]];
        for (got, want) in c.into_iter().zip(want) {
            assert!(
                (got - want).abs() < 0.006,
                "{name} at {x}, {y}: {c:?}, AE {want}"
            );
        }
    };
    let spot = |render, intensity| {
        vec![
            p(1, 240., 135.),
            p(2, 240., 135.),
            f(3, 100.),
            f(4, 40.),
            f(5, 0.),
            (6, Value::Color([1., 0.5, 0.25, 1.])),
            f(7, intensity),
            i(8, render),
        ]
    };
    // The light by itself, laid over, added, and what is out of a shadow.
    look(
        "CC Spotlight",
        spot(1, 60.),
        240,
        135,
        [0.6, 0.301, 0.15, 0.6],
    );
    look(
        "CC Spotlight",
        spot(1, 60.),
        120,
        135,
        [0.548, 0.275, 0.138, 0.548],
    );
    look(
        "CC Spotlight",
        spot(3, 60.),
        240,
        135,
        [0.55, 0.275, 0.45, 0.5],
    );
    look(
        "CC Spotlight",
        spot(4, 60.),
        240,
        135,
        [0.25, 0.125, 0.375, 0.5],
    );
    look("CC Spotlight", spot(4, 60.), 2, 135, [0.1, 0.05, 0.15, 0.5]);
    look("CC Spotlight", spot(4, 150.), 2, 135, [0., 0., 0., 0.5]);
    // Rays fade with the distance from the ring; Add and Screen over the layer.
    let rays = |blend, shape| {
        vec![
            f(1, 100.),
            p(2, 240., 135.),
            f(3, 100.),
            f(4, 50.),
            i(5, shape),
            i(9, blend),
        ]
    };
    look(
        "CC Light Rays",
        rays(1, 1),
        280,
        135,
        [0.0885, 0.0443, 0.1328, 0.177],
    );
    look(
        "CC Light Rays",
        rays(1, 2),
        297,
        192,
        [0.0656, 0.0328, 0.0984, 0.131],
    );
    look(
        "CC Light Rays",
        rays(2, 1),
        280,
        135,
        [0.3385, 0.1693, 0.5078, 0.5885],
    );
    look(
        "CC Light Rays",
        rays(4, 1),
        280,
        135,
        [0.3164, 0.1637, 0.458, 0.5885],
    );
    // A quarter of the light 45 degrees off: the cosine's fourth power.
    let vignette = |amount, angle| vec![f(1, amount), f(2, angle), p(3, 240., 135.5), f(5, 0.)];
    look(
        "CS Vignette",
        vignette(100., 90.),
        0,
        135,
        [0.0626, 0.0313, 0.0939, 0.5],
    );
    look(
        "CS Vignette",
        vignette(-100., 45.),
        0,
        135,
        [0.343, 0.1716, 0.5147, 0.5],
    );
}

#[test]
fn flo_motion_reads_where_ae_does() {
    check(
        "CC Flo Motion",
        &[
            p(2, 160., 90.),
            f(3, 6.),
            p(4, 320., 180.),
            f(5, -4.),
            b(6, false),
            f(8, 1.),
        ],
        [
            at(62.5, 59.0),
            at(279.8, 122.5),
            at(305.4, 188.4),
            at(350.4, 76.9),
            at(334.2, 197.0),
        ],
    );
    check(
        "CC Flo Motion",
        &[
            p(2, 160., 90.),
            f(3, 20.),
            p(4, 320., 180.),
            f(5, 0.),
            b(6, false),
            f(8, 1.5),
        ],
        [
            at(72.0, 61.0),
            at(235.4, 105.5),
            at(284.8, 187.5),
            at(378.3, 52.0),
            at(326.5, 243.4),
        ],
    );
}

#[test]
fn spheres_and_cylinders_show_what_ae_does() {
    // Only ambient light: the picture as it lies on them.
    let sphere = |more: &[(u32, Value)]| {
        let mut params = vec![
            f(6, 130.),
            p(7, 240., 135.),
            f(16, 100.),
            f(17, 0.),
            f(18, 0.),
            f(10, 0.),
        ];
        params.extend_from_slice(more);
        params
    };
    check(
        "CC Sphere",
        &sphere(&[]),
        [
            OUT,
            at(224.8, 114.2),
            at(245.9, 149.5),
            at(308.0, 86.0),
            at(273.0, 182.1),
        ],
    );
    check(
        "CC Sphere",
        &sphere(&[f(2, 30.), f(3, 40.), f(4, 50.), i(26, 3)]),
        [
            OUT,
            at(153.4, 157.7),
            at(192.9, 159.4),
            at(171.3, 70.5),
            at(231.9, 152.7),
        ],
    );
    check(
        "CC Sphere",
        &sphere(&[i(8, 3), f(3, 25.)]),
        [
            OUT,
            at(467.6, 109.0),
            at(440.4, 153.5),
            at(361.4, 79.9),
            at(404.3, 192.3),
        ],
    );
    let cylinder = |more: &[(u32, Value)]| {
        let mut params = vec![f(21, 100.), f(22, 0.), f(23, 0.), f(15, 0.)];
        params.extend_from_slice(more);
        params
    };
    check(
        "CC Cylinder",
        &cylinder(&[f(2, 160.)]),
        [
            OUT,
            at(225.5, 107.4),
            at(245.4, 155.4),
            at(290.4, 72.4),
            at(265.3, 195.4),
        ],
    );
    check(
        "CC Cylinder",
        &cylinder(&[f(2, 160.), f(9, 30.), f(10, 40.), f(11, 50.), i(27, 2)]),
        [OUT, EDGE, OUT, at(18.5, 99.5), at(335.4, 59.0)],
    );
    check(
        "CC Cylinder",
        &cylinder(&[f(2, 150.), f(4, 60.), f(5, -30.), f(6, -60.), f(9, 20.)]),
        [
            OUT,
            at(179.4, 110.5),
            at(204.5, 150.4),
            at(240.5, 71.5),
            at(225.5, 185.5),
        ],
    );
}

/// The ends of every control, a layer that is partly there, 8 bpc and float:
/// nothing but finite pixels comes out.
#[test]
fn extreme_controls_draw_finite_pixels() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(48, 32);
    let input = Pixels::new(rect, |x, y| {
        let a = (x % 9) as f32 / 8.;
        [a * x as f32 / 47., a * y as f32 / 31., a * 0.3, a]
    });
    for name in [
        "CC Lens",
        "CC Smear",
        "CS HexTile",
        "CC Kaleida",
        "CC Bender",
        "CC Split",
        "CC Split 2",
        "CC Griddler",
        "CC Bend It",
        "CC Page Turn",
        "CC Radial Blur",
        "CC Scale Wipe",
        "CC Spotlight",
        "CS Vignette",
        "CC Light Rays",
        "CC Sphere",
        "CC Cylinder",
        "CC Glass",
        "CC Plastic",
        "CC Flo Motion",
        "CC Light Wipe",
        "CC Mr. Smoothie",
    ] {
        let fx = builtin(name);
        let mut rng = Rng::of(name);
        for round in 0..24 {
            let mut params = values(fx, &mut rng, [48., 32.]);
            for (id, value) in &mut params {
                let kind = &fx.def().param(*id).unwrap().kind;
                let ParamKind::Slider {
                    valid_min,
                    valid_max,
                    ..
                } = kind
                else {
                    continue;
                };
                // Off, or as far as the control goes.
                let end = match (rng.next() * 6.) as u32 {
                    0 => valid_min.max(0.),
                    1 => *valid_min,
                    2 => *valid_max,
                    _ => continue,
                };
                *value = Value::Float(end);
            }
            let said = format!("{name} {round}: {params:?}");
            let float = round % 2 == 0;
            let out = run_depth(&gpu, F32, fx, params, &input, rect, 1., float);
            for y in 0..32 {
                for x in 0..48 {
                    let c = out.get(x, y);
                    assert!(c.iter().all(|v| v.is_finite()), "{said} at {x}, {y}: {c:?}");
                    assert!((0. ..=1.).contains(&c[3]), "{said} at {x}, {y}: {c:?}");
                }
            }
        }
    }
}

/// CC Mr. Smoothie takes its colors from between the samples in 256 steps, by a
/// flow layer stretched to the layer's size (AE 26.2.1).
#[test]
fn smoothie_follows_a_flow_of_any_size() {
    use bae_effects::Standalone;
    use bae_model::PrimPath;
    use bae_render::{EffectParams, effect::LayerDependency};
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(256, 200);
    let input = Pixels::new(rect, |x, y| [x as f32 / 255., y as f32 / 255., 0.5, 1.]);
    let flow = Pixels::new(IRect::from_size(256, 100), |x, _| {
        let v = x as f32 / 255.;
        [v, v, v, 1.]
    });
    for (order, phase, at) in [
        (1, 0., [0.117, 0.5, 0.75]),
        (2, 0., [0.883, 0.5, 0.25]),
        (3, 0., [0.234, 0.996, 0.5]),
        (4, 0., [0.766, 0.004, 0.5]),
        (1, 90., [0.366, 0.749, 0.03]),
    ] {
        let layer = PrimPath::new("/comps/main/layers/b").unwrap();
        let params = vec![
            (1, Value::PrimRef(layer.clone())),
            f(3, 0.),
            p(4, 20., 40.),
            p(5, 220., 160.),
            f(6, phase),
            i(7, order),
        ];
        let inst = instance("CC Mr. Smoothie", params);
        let p = EffectParams {
            layer_bounds: rect,
            ..EffectParams::new(&inst)
        };
        let mut target = Standalone::new(gpu.clone(), F32);
        let dependency = LayerDependency::source(layer, p.comp_time);
        target.set_effect_inputs(vec![(dependency, flow.upload(&gpu, F32))], vec![]);
        let fx = builtin("CC Mr. Smoothie");
        let out = fx.render(&mut target, &p, &input.upload(&gpu, F32), rect);
        let out = out.unwrap();
        target.finish().unwrap();
        let out = Pixels::download(&gpu, &out);
        let last = if phase == 0. { 192 } else { 200 };
        for (x, t) in [30, 128, last].into_iter().zip(at) {
            for y in [10, 180] {
                let c = out.get(x, y).map(|c| c * 255.);
                let near =
                    (c[0] - 20. - 200. * t).abs() < 0.8 && (c[1] - 40. - 120. * t).abs() < 0.8;
                assert!(near, "{order} {phase} at {x}, {y}: {c:?}, AE {t}");
            }
        }
    }
}

/// The colors between CC Mr. Smoothie's samples, over a hard edge: means of a square as
/// wide as four steps from A to B (AE 26.2.1, of 255). The samples' transparency comes
/// along, and what lies outside the layer is transparent.
#[test]
fn smoothie_takes_the_mean_of_four_steps() {
    use bae_effects::Standalone;
    use bae_model::PrimPath;
    use bae_render::{EffectParams, effect::LayerDependency};
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(1024, 200);
    let white = |on: bool| if on { [1.; 4] } else { [0., 0., 0., 1.] };
    let upright = Pixels::new(rect, |x, _| white(x >= 512));
    let level = Pixels::new(rect, |_, y| white(y >= 100));
    let diagonal = Pixels::new(rect, |x, y| white(x - 512 + y - 100 >= 0));
    let steep = Pixels::new(rect, |x, y| white((x - 512) * 3 - (y - 100) >= 0));
    let half = Pixels::new(rect, |x, _| if x >= 512 { [0.5; 4] } else { [0.; 4] });
    let flow = Pixels::new(rect, |x, _| {
        let v = x as f32 / 1023.;
        [v, v, v, 1.]
    });
    let run = |input: &Pixels, a: [f64; 2], b: [f64; 2]| {
        let layer = PrimPath::new("/comps/main/layers/b").unwrap();
        let params = vec![
            (1, Value::PrimRef(layer.clone())),
            f(3, 0.),
            p(4, a[0], a[1]),
            p(5, b[0], b[1]),
        ];
        let inst = instance("CC Mr. Smoothie", params);
        let p = EffectParams {
            layer_bounds: rect,
            ..EffectParams::new(&inst)
        };
        let mut target = Standalone::new(gpu.clone(), F32);
        let dependency = LayerDependency::source(layer, p.comp_time);
        target.set_effect_inputs(vec![(dependency, flow.upload(&gpu, F32))], vec![]);
        let fx = builtin("CC Mr. Smoothie");
        let roi = IRect::new(256, 60, 768, 68);
        let out = fx.render(&mut target, &p, &input.upload(&gpu, F32), roi);
        let out = out.unwrap();
        target.finish().unwrap();
        Pixels::download(&gpu, &out)
    };
    for (input, a, b, want) in [
        (
            &upright,
            [504., 100.],
            [520., 100.],
            [(470, 82.2), (480, 121.9), (500, 201.4)].as_slice(),
        ),
        (
            &upright,
            [448., 100.],
            [576., 100.],
            &[(496, 0.), (504, 40.1), (512, 167.6), (516, 227.3)],
        ),
        (
            &upright,
            [12., 100.],
            [1012., 100.],
            &[(503, 0.), (508, 48.), (512, 111.8), (522, 246.1)],
        ),
        (
            &diagonal,
            [448., 36.],
            [576., 164.],
            &[(500, 2.5), (504, 19.1), (508, 63.4), (516, 204.3)],
        ),
        (
            &level,
            [448., 36.],
            [576., 164.],
            &[(500, 20.6), (504, 65.7), (512, 155.8), (520, 242.2)],
        ),
        (
            &steep,
            [482., 20.],
            [542., 180.],
            &[(296, 11.3), (320, 37.), (400, 73.6), (600, 191.7)],
        ),
    ] {
        let out = run(input, a, b);
        for &(x, want) in want {
            let c = out.get(x, 64);
            let near = (c[0] * 255. - want).abs() < 0.8 && (c[3] - 1.).abs() < 1e-3;
            assert!(near, "{a:?} {b:?} at {x}: {c:?}, AE {want}");
        }
    }
    let out = run(&half, [448., 100.], [576., 100.]);
    assert!(out.get(520, 64).iter().all(|v| (v - 0.5).abs() < 1e-3));
    assert!(out.get(490, 64).iter().all(|v| v.abs() < 1e-3));
    let out = run(&upright, [900., 100.], [1156., 100.]);
    // (Read around 1020 and around 1040.)
    let (inside, outside) = (out.get(480, 64), out.get(560, 64));
    assert!((inside[3] - 1.).abs() < 1e-3 && outside == [0.; 4]);
}

/// 48 × 32 pixels, each of its own color.
fn swatches() -> Pixels {
    Pixels::new(IRect::from_size(48, 32), |x, y| {
        [x * 5 % 256, y * 7 % 256, (x + y) * 3 % 256, 255].map(|v| v as f32 / 255.)
    })
}

fn check_colors(got: &Pixels, at: [(i32, i32); 5], want: [[u8; 4]; 5], what: &str) {
    for ((x, y), want) in at.into_iter().zip(want) {
        let c = got.get(x, y).map(|v| v * 255.);
        assert!(
            c.iter()
                .zip(want)
                .all(|(a, b)| (a - f32::from(b)).abs() < 2.1),
            "{what} at {x}, {y}: {c:?}, AE {want:?}"
        );
    }
}

/// What the plug-ins of AE 26.2.1 draw of [`swatches`], 8 bits.
#[test]
fn threshold_offset_and_tiler_draw_what_ae_does() {
    let Some(gpu) = context() else { return };
    let input = swatches();
    let points = [(5, 4), (17, 9), (29, 21), (40, 13), (11, 27)];
    #[rustfmt::skip]
    let cases = [
        ("CC Threshold", vec![f(1, 0.4)], [[0, 0, 0, 255], [0, 0, 0, 255], [255, 255, 255, 255], [255, 255, 255, 255], [255, 255, 255, 255]]),
        ("CC Threshold", vec![f(1, 0.4), i(2, 2)], [[0, 0, 0, 255], [0, 0, 0, 255], [255, 255, 255, 255], [255, 0, 255, 255], [0, 255, 255, 255]]),
        ("CC Threshold", vec![f(1, 0.4), i(2, 3)], [[0, 0, 0, 255], [0, 0, 0, 255], [0, 0, 0, 255], [255, 255, 255, 255], [255, 255, 255, 255]]),
        ("CC Threshold", vec![f(1, 0.5), b(3, true), f(4, 0.3)], [[186, 187, 187, 255], [204, 197, 202, 255], [44, 44, 45, 255], [60, 27, 48, 255], [17, 57, 34, 255]]),
        ("CC Color Offset", vec![f(1, 40.0), f(2, -70.0), f(3, 200.0)], [[53, 20, 169, 255], [113, 13, 220, 255], [173, 97, 219, 255], [228, 41, 210, 255], [83, 139, 255, 255]]),
        ("CC Color Offset", vec![f(1, 100.0), f(2, 100.0), f(3, 100.0), i(4, 2)], [[96, 99, 98, 255], [156, 134, 149, 255], [216, 218, 221, 255], [240, 162, 230, 255], [126, 251, 185, 255]]),
        ("CC Color Offset", vec![f(1, 150.0), f(2, 40.0), f(3, -60.0), i(4, 3)], [[174, 61, 1, 255], [232, 104, 25, 255], [254, 188, 84, 255], [247, 134, 93, 255], [210, 223, 52, 255]]),
        ("CC Tiler", vec![f(1, 0.37), p(2, 20.0, 11.0)], [[129, 156, 145, 255], [63, 44, 57, 255], [223, 63, 161, 255], [143, 119, 137, 255], [209, 175, 201, 255]]),
        ("CC Tiler", vec![f(1, 0.7), p(2, 24.0, 16.0)], [[219, 208, 220, 255], [70, 44, 61, 255], [155, 166, 164, 255], [233, 85, 176, 255], [28, 13, 22, 255]]),
        ("CC Tiler", vec![f(1, 0.0), p(2, 24.0, 16.0)], [[148, 25, 99, 255], [148, 137, 147, 255], [148, 137, 147, 255], [88, 25, 63, 255], [148, 137, 147, 255]]),
    ];
    for (name, params, want) in cases {
        let what = format!("{name} {params:?}");
        let got = run(&gpu, F32, builtin(name), params, &input, input.rect, 1.);
        check_colors(&got, points, want, &what);
    }
}

/// Every tiling of CC RepeTile but the random one, around [`swatches`]: what its plug-in
/// draws, in the last with half of Blend Borders.
#[test]
fn every_tiling_repeats_as_in_ae() {
    let Some(gpu) = context() else { return };
    let input = swatches();
    let points = [(-12, 5), (60, 20), (20, -10), (53, 38), (49, 14)];
    #[rustfmt::skip]
    let cases = [
        (1, 0.0, [[180, 35, 123, 255], [60, 140, 96, 255], [100, 154, 126, 255], [25, 42, 33, 255], [5, 98, 45, 255]]),
        (2, 0.0, [[55, 35, 48, 255], [175, 140, 165, 255], [135, 154, 147, 255], [25, 42, 33, 255], [230, 98, 180, 255]]),
        (3, 0.0, [[180, 182, 186, 255], [60, 77, 69, 255], [100, 63, 87, 255], [25, 42, 33, 255], [5, 119, 54, 255]]),
        (4, 0.0, [[55, 35, 48, 255], [175, 140, 165, 255], [100, 63, 87, 255], [210, 175, 201, 255], [230, 98, 180, 255]]),
        (5, 0.0, [[55, 182, 111, 255], [175, 77, 138, 255], [135, 63, 108, 255], [25, 42, 33, 255], [230, 119, 189, 255]]),
        (6, 0.0, [[25, 140, 75, 255], [100, 196, 144, 255], [110, 140, 126, 255], [105, 42, 81, 255], [70, 119, 93, 255]]),
        (7, 0.0, [[130, 140, 138, 255], [55, 196, 117, 255], [45, 140, 87, 255], [105, 42, 81, 255], [85, 119, 102, 255]]),
        (8, 0.0, [[25, 77, 48, 255], [100, 21, 69, 255], [110, 77, 99, 255], [105, 42, 81, 255], [70, 98, 84, 255]]),
        (9, 0.0, [[25, 77, 48, 255], [100, 21, 69, 255], [45, 140, 87, 255], [50, 175, 105, 255], [70, 98, 84, 255]]),
        (11, 0.0, [[0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0]]),
        (12, 0.0, [[100, 35, 75, 255], [140, 140, 144, 255], [100, 154, 126, 255], [105, 42, 81, 255], [85, 98, 93, 255]]),
        (13, 0.0, [[130, 140, 138, 255], [100, 21, 69, 255], [45, 140, 87, 255], [50, 175, 105, 255], [70, 98, 84, 255]]),
        (14, 0.0, [[25, 77, 48, 255], [55, 196, 117, 255], [110, 77, 99, 255], [50, 175, 105, 255], [85, 119, 102, 255]]),
        (15, 0.0, [[55, 182, 111, 255], [55, 196, 117, 255], [110, 77, 99, 255], [50, 175, 105, 255], [85, 119, 102, 255]]),
        (16, 0.0, [[0, 35, 15, 255], [235, 140, 201, 255], [100, 0, 60, 255], [235, 217, 234, 255], [235, 98, 183, 255]]),
        (17, 0.0, [[180, 35, 123, 255], [60, 140, 96, 255], [215, 154, 195, 255], [140, 42, 102, 255], [5, 98, 45, 255]]),
        (2, 0.5, [[55, 35, 48, 255], [175, 140, 165, 255], [135, 154, 147, 255], [25, 42, 33, 255], [230, 98, 180, 255]]),
    ];
    let around = IRect::new(-17, -21, 78, 49);
    for (tiling, blend, want) in cases {
        let params = vec![
            f(1, 30.),
            f(2, 40.),
            f(3, 17.),
            f(4, 21.),
            i(5, tiling),
            f(6, blend),
        ];
        let got = run(
            &gpu,
            F32,
            builtin("CC RepeTile"),
            params,
            &input,
            around,
            1.,
        );
        check_colors(
            &got,
            points,
            want,
            &format!("tiling {tiling}, blend {blend}"),
        );
    }
}

/// CC Ripple Pulse with a level that rises by 100 a second over a Time Span of one: the
/// wave takes it to the farthest corner, and the picture moves by 2.5 pixels at an
/// Amplitude of 1000, as by its plug-in.
#[test]
fn a_pulse_goes_out_as_in_ae() {
    use bae_model::Time;
    use bae_render::{EffectParams, effect::ParameterSample};
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(481, 271);
    let input = Pixels::new(rect, |x, y| [x as f32, y as f32, 0., 1.]);
    let fx = builtin("CC Ripple Pulse");
    let draw = |amplitude, bump| {
        let values = vec![p(1, 100., 50.), f(3, 1.), f(4, amplitude), b(5, bump)];
        let instance = instance("CC Ripple Pulse", values);
        let base = EffectParams {
            time: Time::from_seconds(1.6),
            layer_bounds: rect,
            ..EffectParams::new(&instance)
        };
        let level = |time: Time| ParameterSample {
            time,
            values: vec![(2, Value::Float(100. * time.as_seconds()))],
        };
        let samples: Vec<_> = fx
            .effect()
            .parameter_times(&base)
            .into_iter()
            .map(level)
            .collect();
        let params = EffectParams {
            parameter_samples: &samples,
            ..base
        };
        let mut target = bae_effects::Standalone::new(gpu.clone(), F32);
        let out = fx
            .render(&mut target, &params, &input.upload(&gpu, F32), rect)
            .unwrap();
        target.finish().unwrap();
        Pixels::download(&gpu, &out)
    };
    let moved = draw(1000., false);
    for (x, y, want) in [
        (300, 50, (302.5, 50.)),
        (100, 200, (100., 202.5)),
        (180, 110, (182., 111.5)),
    ] {
        let c = moved.get(x, y);
        assert!(
            (c[0] - want.0).abs() < 0.02 && (c[1] - want.1).abs() < 0.02,
            "{x}, {y}: {c:?}"
        );
    }
    // 0.5, and a quarter of what the level was when the wave set out, in all channels of
    // the straight picture.
    let bump = draw(100., true);
    let corner = 440.45_f32;
    for (x, y) in [(100, 50), (300, 50), (480, 270)] {
        let r = ((x - 100) as f32).hypot((y - 50) as f32);
        let want = 0.5 + 0.25 * (1.6 - r / corner);
        let got = bump.get(x, y);
        assert!(
            got.into_iter()
                .zip([want * want, want * want, want * want, want])
                .all(|(v, w)| (v - w).abs() < 0.001),
            "{x}, {y}: {got:?}, {want}"
        );
    }
}

/// CC Glass over [`swatches`] with its own blue as the bumps and no Softness: what its
/// plug-in draws. A pixel is the mean of what lies as far uphill as the surface moves
/// it and half of that further on; past an edge that folds back.
#[test]
fn glass_smears_what_it_moves_as_in_ae() {
    let Some(gpu) = context() else { return };
    let input = swatches();
    let points = [(5, 4), (17, 9), (29, 21), (44, 13), (8, 26)];
    let plain = [f(17, 100.), f(18, 0.), f(19, 0.)];
    #[rustfmt::skip]
    let cases = [
        (25., 100., &plain[..], [[67, 87, 78, 255], [127, 121, 129, 255], [187, 204, 200, 255], [191, 150, 179, 255], [81, 169, 121, 255]]),
        (60., 60., &plain[..], [[137, 185, 162, 255], [197, 151, 183, 255], [168, 67, 129, 255], [93, 123, 108, 255], [152, 32, 105, 255]]),
        (25., -100., &plain[..], [[17, 31, 24, 255], [60, 27, 48, 255], [120, 111, 120, 255], [195, 55, 141, 255], [15, 146, 72, 255]]),
        (25., 40., &[], [[45, 56, 50, 255], [110, 93, 105, 255], [175, 184, 183, 255], [244, 124, 199, 255], [61, 222, 131, 255]]),
    ];
    for (height, displacement, more, want) in cases {
        let mut params = vec![i(3, 3), f(4, 0.), f(5, height), f(6, displacement)];
        params.extend_from_slice(more);
        let got = run(
            &gpu,
            F32,
            builtin("CC Glass"),
            params,
            &input,
            input.rect,
            1.,
        );
        let what = format!("Height {height}, Displacement {displacement}");
        check_colors(&got, points, want, &what);
    }
}

/// CC Blobbylize and CC Plastic over [`swatches`] with one of its channels as the
/// surface: what their plug-ins draw, premultiplied. Where a surface is cut, a pixel is
/// there as far as the highest of it, the one before and the one above is over the cut.
#[test]
fn surfaces_end_where_ae_cuts_them() {
    let Some(gpu) = context() else { return };
    let input = swatches();
    let blob = |property, softness, cut| {
        let plain = [f(16, 100.), f(17, 0.), f(18, 0.)];
        [
            vec![i(3, property), f(4, softness), f(5, cut)],
            plain.to_vec(),
        ]
        .concat()
    };
    #[rustfmt::skip]
    let cases = [
        ("CC Blobbylize", blob(1, 0., 30.), [(16, 6), (16, 18), (17, 8), (17, 24), (9, 9)],
            [[41, 29, 36, 177], [41, 87, 62, 177], [65, 56, 63, 255], [65, 168, 111, 255], [0; 4]]),
        ("CC Blobbylize", blob(2, 3., 45.), [(9, 17), (18, 17), (0, 22), (0, 29), (20, 5)],
            [[26, 53, 39, 153], [53, 53, 55, 153], [0, 136, 58, 255], [0, 194, 83, 255], [0; 4]]),
        ("CC Plastic", vec![i(3, 3), f(4, 0.), f(6, 20.), f(7, 70.)], [(20, 0), (40, 8), (44, 15), (7, 23), (3, 3)],
            [[103, 17, 69, 255], [198, 57, 143, 255], [219, 105, 176, 255], [40, 158, 92, 255], [0; 4]]),
    ];
    for (name, params, points, want) in cases {
        let what = format!("{name} {params:?}");
        let got = run(&gpu, F32, builtin(name), params, &input, input.rect, 1.);
        check_colors(&got, points, want, &what);
    }
}
