//! The effects only Premiere has, against its own frames, and what its panel lists.

mod common;

use bae_effects::{Standalone, premiere};
use bae_model::Value;
use bae_render::{EffectParams, IRect};
use common::*;

const FRAMES: &str = include_str!("premiere/clip.txt");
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
    let Some(gpu) = context() else { return };
    let mut wrong = Vec::new();
    for line in FRAMES.lines().filter(|l| !l.starts_with('#')) {
        let of: Vec<_> = line.split('|').collect();
        let (input, places) = picture(of[1]);
        let params = (of[2].split(',').filter(|s| !s.is_empty()))
            .map(|s| {
                let (id, value) = s.split_once('=').unwrap();
                let value = match value {
                    "b1" => Value::Bool(true),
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
            if off.fold(0.0, f32::max) > 2.6 {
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
    assert_eq!(list.len(), 57 + premiere::own().len());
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
}
