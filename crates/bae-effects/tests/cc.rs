//! CC effects against what AE 26.2's own plug-ins draw. The ones that move the
//! picture are rendered on a picture that holds its own coordinates.
mod common;
use bae_model::Value;
use bae_render::IRect;
use common::*;

const SIZE: (i32, i32) = (480, 270);
const POINTS: [(i32, i32); 5] = [(100, 70), (210, 100), (250, 160), (330, 60), (290, 210)];
/// Nothing is drawn there.
const OUT: Option<(f32, f32)> = None;
/// On an edge, where the plug-ins' own smoothing shows: not compared.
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
