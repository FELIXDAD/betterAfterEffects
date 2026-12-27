//! The effects only Premiere has, against its own frames, and what its panel lists.

mod common;

use bae_effects::{Standalone, premiere};
use bae_model::Value;
use bae_render::{EffectParams, IRect};
use common::*;

const FRAMES: &str = include_str!("premiere/clip.txt");
const MORE: &str = include_str!("premiere/more.txt");
const PLACES: [(i32, i32); 8] = [
    (5, 90),
    (50, 20),
    (70, 70),
    (150, 30),
    (160, 100),
    (250, 150),
    (270, 90),
    (310, 8),
];
const SMALLER: [(i32, i32); 8] = [
    (8, 8),
    (20, 40),
    (61, 70),
    (100, 20),
    (130, 99),
    (170, 55),
    (210, 110),
    (250, 30),
];

/// Where the frames of `more.txt` are looked at: along a row or two, and a column.
const ALONG: [(i32, i32); 8] = [
    (4, 64),
    (60, 64),
    (100, 32),
    (118, 64),
    (124, 64),
    (129, 64),
    (134, 32),
    (150, 64),
];
const ACROSS: [(i32, i32); 8] = [
    (3, 90),
    (30, 90),
    (160, 4),
    (90, 90),
    (160, 60),
    (250, 90),
    (314, 90),
    (160, 170),
];

/// The colours of `chart`: hues that get paler above, a ramp with white squares and six
/// patches below.
fn chart(x: i32, y: i32) -> [f32; 3] {
    let (fx, fy) = (x as f32 / 255.0, y as f32 / 127.0);
    if y < 64 {
        let s = 1.0 - 0.5 * fy;
        return [5.0, 3.0, 1.0].map(|n| {
            let k = (n + fx * 6.0) % 6.0;
            1.0 - s * k.min(4.0 - k).clamp(0.0, 1.0)
        });
    }
    if x < 128 {
        let square = (x / 16 + y / 16) % 5 == 0;
        return [if square { 1.0 } else { fx * 2.0 }; 3];
    }
    const PATCHES: [[f32; 3]; 6] = [
        [0.85, 0.62, 0.50],
        [0.35, 0.55, 0.85],
        [0.10, 0.65, 0.20],
        [0.95, 0.85, 0.10],
        [0.60, 0.10, 0.45],
        [0.05, 0.05, 0.05],
    ];
    PATCHES[((x - 128) / 22 + y / 22) as usize % 6]
}

/// The pictures Premiere was given (`bridges/pr/effects/footage.sh`), and where to look.
fn picture(name: &str) -> (Pixels, [(i32, i32); 8]) {
    let level = |v: f32| (v * 255.0 + 0.5).floor() / 255.0;
    let small = IRect::from_size(256, 128);
    match name {
        "place" => {
            let at = |i: i32, n: f32| level(0.2 + 0.6 * i as f32 / n);
            let f = |x, y| [at(x, 319.0), at(y, 179.0), 0.2, 1.0];
            (Pixels::new(IRect::from_size(320, 180), f), PLACES)
        }
        "ramp" => {
            let f = |x, y| {
                let v = level(x as f32 / 255.0 * if y < 64 { 1.0 } else { 0.5 });
                [v, v, v, 1.0]
            };
            (Pixels::new(small, f), SMALLER)
        }
        "step" | "line" | "chart" => {
            let f = |x: i32, y: i32| {
                let [r, g, b] = match name {
                    "step" => [f32::from(u8::from(x >= 128)); 3],
                    "line" => [f32::from(u8::from(x == 128)); 3],
                    _ => chart(x, y).map(level),
                };
                [r, g, b, 1.0]
            };
            (Pixels::new(small, f), ALONG)
        }
        _ => {
            let f = |x, y| {
                let n = y * 256 + x;
                let [r, g, b] = [n % 32, n / 32 % 32, n / 1024].map(|k| level(k as f32 / 31.0));
                [r, g, b, 1.0]
            };
            (Pixels::new(small, f), SMALLER)
        }
    }
}

#[test]
fn they_are_what_premiere_draws() {
    compared(FRAMES, None, 2.6);
}

#[test]
fn the_blurs_and_the_older_ones_are_too() {
    compared(MORE, Some([ALONG, ACROSS]), 4.0);
}

/// `places`: of the small pictures and of the larger one, where they are not each picture's own.
fn compared(frames: &str, places: Option<[[(i32, i32); 8]; 2]>, off_by: f32) {
    let Some(gpu) = context() else { return };
    let mut wrong = Vec::new();
    for line in frames.lines().filter(|l| !l.starts_with('#')) {
        let of: Vec<_> = line.split('|').collect();
        let (input, own) = picture(of[1]);
        let places = places.map_or(own, |[small, large]| match input.rect.width() {
            256 => small,
            _ => large,
        });
        let params = (of[2].split(',').filter(|s| !s.is_empty()))
            .map(|s| {
                let (id, value) = s.split_once('=').unwrap();
                let value = match value {
                    "b1" => Value::Bool(true),
                    "b0" => Value::Bool(false),
                    number => Value::Float(number.parse().unwrap()),
                };
                (id.parse().unwrap(), value)
            })
            .collect();
        let fx = (premiere::own().iter())
            .find(|e| e.info.match_name == of[0])
            .unwrap();
        let inst = instance(of[0], params);
        let p = EffectParams {
            float: false,
            layer_bounds: input.rect,
            ..EffectParams::new(&inst)
        };
        let mut target = Standalone::new(gpu.clone(), F16);
        let image = input.upload(&gpu, F16);
        let out = fx.render(&mut target, &p, &image, input.rect).unwrap();
        target.finish().unwrap();
        let out = Pixels::download(&gpu, &out);
        for (i, (x, y)) in places.into_iter().enumerate() {
            let want: [f32; 4] = std::array::from_fn(|c| {
                f32::from(u8::from_str_radix(&of[3][8 * i + 2 * c..][..2], 16).unwrap()) / 255.0
            });
            let (got, want) = (out.get(x, y), premultiply(want));
            let off = (0..4).map(|c| (got[c] - want[c]).abs() * 255.0);
            // (Premiere turns the picture to blur it at an angle, and it comes back a pixel aside.)
            let turned = of[0] == "AE.ADBE Motion Blur" && of[2].starts_with("1=45");
            if off.fold(0.0, f32::max) > if turned { 14.0 } else { off_by } {
                let [got, want] = [got, want].map(|c| c.map(|v| (v * 255.0).round()));
                wrong.push(format!(
                    "{} {}, {x} {y}: {got:?}, not {want:?}",
                    of[0], of[2]
                ));
            }
        }
    }
    let n = wrong.len();
    assert!(wrong.is_empty(), "{n} places:\n{}", wrong.join("\n"));
}

/// Opacity, and the alpha turned round or shown.
#[test]
fn alpha_is_adjusted() {
    let Some(gpu) = context() else { return };
    let fx = (premiere::own().iter())
        .find(|e| e.info.match_name == "ADBE Alpha Adjust")
        .unwrap();
    let r = IRect::from_size(8, 8);
    let input = Pixels::new(r, |_, _| [0.4, 0.2, 0.1, 0.5]);
    let of = |params| run_depth(&gpu, F32, fx, params, &input, r, 1.0, false).get(3, 3);
    let close = |got: [f32; 4], want: [f32; 4]| {
        assert!(
            (0..4).all(|c| (got[c] - want[c]).abs() < 0.003),
            "{got:?}, not {want:?}"
        );
    };
    close(of(vec![(1, Value::Float(50.0))]), [0.2, 0.1, 0.05, 0.25]);
    close(of(vec![(2, Value::Bool(true))]), [0.8, 0.4, 0.2, 1.0]);
    let turned = vec![(1, Value::Float(60.0)), (3, Value::Bool(true))];
    close(of(turned), [0.24, 0.12, 0.06, 0.3]);
    close(of(vec![(4, Value::Bool(true))]), [0.25, 0.25, 0.25, 0.5]);
}

#[test]
fn the_panel_lists_them_with_premieres_names() {
    let list = premiere::list();
    // (What Premiere draws in its own way is there once.)
    let shared = 57 - bae_interop_edit::AS_PREMIERE.len();
    assert_eq!(list.len(), shared + premiere::own().len());
    for e in &list {
        let name = e.info.match_name.as_str();
        assert_eq!(e.def.match_name, name);
        assert!(
            !e.info.name.is_empty() && !e.info.name_zh.is_empty(),
            "{name}"
        );
        assert_ne!(
            premiere::category_zh(&e.info.category),
            "其他",
            "{}",
            e.info.category
        );
        for p in &e.def.params {
            let grouped = matches!(p.kind, bae_model::ParamKind::GroupEnd);
            assert!(
                grouped || e.info.param_name_zh(p.id).is_some(),
                "{name}: {}",
                p.name
            );
        }
    }
    // Those After Effects does not have are not among its.
    for own in premiere::own() {
        assert!(
            bae_effects::get(&own.info.match_name).is_none(),
            "{}",
            own.info.match_name
        );
    }
    // A sequence of a project has these with `AE.`, and only these.
    let names = premiere::own().iter().map(|e| e.info.match_name.as_str());
    let mut names: Vec<_> = names.filter(|n| n.starts_with("AE.")).collect();
    names.sort_unstable();
    assert_eq!(names, bae_interop_edit::AS_PREMIERE);
}
