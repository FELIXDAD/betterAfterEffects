//! Refine Soft Matte, Refine Hard Matte and Key Cleaner next to numbers read off After
//! Effects 26.2.1 (8 bits a channel).
mod common;

use bae_effects::Standalone;
use bae_model::{Time, Value};
use bae_render::{EffectParams, GpuImage, IRect, ImageAlpha, effect::LayerStage};
use common::*;

const SOFT: &str = "ADBE RefineMatte2";
const HARD: &str = "ADBE RefineRBMatte";
const CLEANER: &str = "ADBE KeyCleaner";

type Values = Vec<(u32, Value)>;

fn on(id: u32) -> (u32, Value) {
    (id, Value::Bool(true))
}
fn off(id: u32) -> (u32, Value) {
    (id, Value::Bool(false))
}
fn number(id: u32, v: f64) -> (u32, Value) {
    (id, Value::Float(v))
}
/// Only what a test turns on.
fn hard(more: Values) -> Values {
    [
        vec![
            number(24, 0.),
            number(6, 0.),
            number(16, 0.),
            off(8),
            off(11),
        ],
        more,
    ]
    .concat()
}
fn soft(more: Values) -> Values {
    [vec![off(24), off(11)], more].concat()
}

/// A layer with straight colours, seen as such where nothing is left of it.
fn straight(gpu: &bae_gpu::GpuContext, pixels: &Pixels) -> GpuImage {
    let mut image = pixels.upload(gpu, F16);
    image.alpha = ImageAlpha::Straight;
    image
}

/// `frames`: the layer so many frames on, where it is not `input`.
fn draw(name: &str, values: Values, input: &Pixels, frames: &[(i64, &Pixels)]) -> Option<Pixels> {
    let gpu = context()?;
    let fx = builtin(name);
    let mut all: Vec<(u32, Value)> = Vec::new();
    for (id, v) in values {
        all.retain(|(i, _)| *i != id);
        all.push((id, v));
    }
    let instance = instance(name, all);
    let now = Time::from_seconds(4.);
    let p = EffectParams {
        layer_bounds: input.rect,
        comp_time: now,
        time: now,
        time_step: Time::from_seconds(0.04),
        ..EffectParams::new(&instance)
    };
    let mut target = Standalone::new(gpu.clone(), F16);
    let layers = fx
        .effect()
        .layer_dependencies(&p)
        .into_iter()
        .map(|d| {
            assert!(matches!(d.stage, LayerStage::BeforeEffect { .. }));
            let n = ((d.time - p.comp_time).as_seconds() / 0.04).round() as i64;
            let picture = frames.iter().find(|f| f.0 == n).map_or(input, |f| f.1);
            (d, straight(&gpu, picture))
        })
        .collect();
    target.set_effect_inputs(layers, vec![]);
    let out = fx
        .render(&mut target, &p, &straight(&gpu, input), input.rect)
        .unwrap();
    target.finish().unwrap();
    assert_eq!(out.rect, input.rect);
    Some(Pixels::download(&gpu, &out))
}

/// Alphas of 255 along row `y` from `x` on.
#[track_caller]
fn assert_alphas(out: &Pixels, [x, y]: [i32; 2], want: &[f32], off_by: f32, what: &str) {
    let got: Vec<f32> = (0..want.len() as i32)
        .map(|i| out.get(x + i, y)[3] * 255.)
        .collect();
    let near = got.iter().zip(want).all(|(a, b)| (a - b).abs() <= off_by);
    assert!(near, "{what}: {got:.0?}, not {want:?}");
}

/// Left half there, right half not, in one colour.
fn half(w: i32, h: i32) -> Pixels {
    Pixels::new(IRect::from_size(w as u32, h as u32), move |x, _| {
        [0.5, 0.5, 0.5, f32::from(x < w / 2)]
    })
}

#[test]
fn a_hard_mattes_feather_contrast_and_shift() {
    let input = half(80, 24);
    for (values, x, want) in [
        (
            vec![number(24, 10.)],
            32,
            &[
                250., 245., 238., 227., 211., 192., 168., 141., 114., 87., 63., 44., 28., 17., 10.,
                5.,
            ][..],
        ),
        (
            vec![number(24, 10.), number(6, 50.)],
            37,
            &[255., 208., 154., 100., 46., 0.],
        ),
        (
            vec![number(24, 10.), number(6, 80.), number(23, 50.)],
            40,
            &[255., 180., 60., 0.],
        ),
        (
            vec![number(24, 10.), number(6, 80.), number(23, -50.)],
            36,
            &[255., 195., 75., 0.],
        ),
        // Nothing to shift without contrast, and nothing to do either without a feather.
        (
            vec![number(24, 10.), number(23, 100.)],
            38,
            &[168., 141., 114., 87.],
        ),
        (
            vec![number(6, 80.), number(23, 50.)],
            38,
            &[255., 255., 0., 0.],
        ),
    ] {
        let Some(out) = draw(HARD, hard(values.clone()), &input, &[]) else {
            return;
        };
        assert_alphas(&out, [x, 12], want, 4., &format!("{values:?}"));
    }
}

/// Columns of alphas, far enough from each other for what blurs.
fn steps(alphas: &'static [f32]) -> Pixels {
    let n = alphas.len() as u32;
    Pixels::new(IRect::from_size(8 * n, 16), |x, _| {
        [0.5, 0.5, 0.5, alphas[x as usize / 8] / 255.]
    })
}

#[test]
fn the_soft_and_the_cleaners_contrast_are_curves_of_their_own() {
    const ALPHAS: &[f32] = &[0., 51., 64., 96., 128., 160., 192., 208., 224., 240., 255.];
    let input = steps(ALPHAS);
    for (name, values, want) in [
        (
            SOFT,
            soft(vec![number(30, 50.)]),
            [0., 0., 0., 3., 15., 53., 126., 169., 207., 236., 255.],
        ),
        (
            SOFT,
            soft(vec![number(30, 100.)]),
            [0., 0., 0., 0., 0., 0., 8., 37., 121., 219., 255.],
        ),
        (
            SOFT,
            soft(vec![number(33, 50.)]),
            [
                0., 162., 179., 205., 223., 234., 244., 247., 250., 253., 255.,
            ],
        ),
    ] {
        let Some(out) = draw(name, values.clone(), &input, &[]) else {
            return;
        };
        let got: Vec<f32> = (0..ALPHAS.len() as i32)
            .map(|i| out.get(8 * i + 4, 8)[3] * 255.)
            .collect();
        assert!(
            got.iter().zip(want).all(|(a, b)| (a - b).abs() < 2.5),
            "{values:?}: {got:.0?}, not {want:?}"
        );
    }
    // Key Cleaner's, on alphas that are the same as far as its window goes.
    let input = steps(&[
        64., 64., 64., 96., 96., 96., 128., 128., 128., 160., 160., 160.,
    ]);
    let Some(out) = draw(CLEANER, vec![number(6, 1.), number(16, 50.)], &input, &[]) else {
        return;
    };
    for (i, want) in [17.5, 55.5, 127.5, 199.5].into_iter().enumerate() {
        assert_alphas(
            &out,
            [24 * i as i32 + 12, 8],
            &[want],
            1.5,
            "alpha contrast",
        );
    }
}

#[test]
fn key_cleaner_puts_the_edge_where_the_colours_change() {
    // Nothing to see: the average of the window.
    let flat = half(80, 40);
    let Some(out) = draw(CLEANER, vec![number(6, 5.)], &flat, &[]) else {
        return;
    };
    assert_alphas(
        &out,
        [34, 20],
        &[
            255., 231., 208., 185., 162., 139., 115., 92., 69., 46., 23., 0.,
        ],
        2.,
        "flat",
    );
    // Half of it is another colour.
    let two = Pixels::new(flat.rect, |x, _| {
        let c = if x < 40 {
            [0.8, 0.25, 0.15]
        } else {
            [0.15, 0.35, 0.8]
        };
        [c[0], c[1], c[2], f32::from(x < 40)]
    });
    let out = draw(CLEANER, vec![number(6, 5.)], &two, &[]).unwrap();
    assert_alphas(
        &out,
        [36, 20],
        &[255., 255., 255., 255., 0., 0., 0., 0.],
        3.,
        "two colours",
    );
    // The matte ends three pixels early: some of the thread comes back.
    let late = Pixels::new(flat.rect, |x, _| {
        let c = if x < 43 {
            [0.8, 0.25, 0.15]
        } else {
            [0.15, 0.35, 0.8]
        };
        [c[0], c[1], c[2], f32::from(x < 40)]
    });
    let out = draw(CLEANER, vec![number(6, 5.)], &late, &[]).unwrap();
    let there = out.get(41, 20)[3];
    assert!(there > 0.5 && out.get(44, 20)[3] < 0.05, "{there}");
    let half_way = draw(CLEANER, vec![number(6, 5.), number(1, 50.)], &late, &[]).unwrap();
    assert!((half_way.get(41, 20)[3] - 0.5 * there).abs() < 0.01);
}

/// The matte ends at 100; what the colours say is `edge`.
fn before(edge: impl Fn(i32, i32) -> f32) -> Pixels {
    let (f, b) = ([0.8, 0.25, 0.15], [0.15, 0.35, 0.8]);
    Pixels::new(IRect::from_size(200, 60), |x, y| {
        let t = edge(x, y);
        let c = [0, 1, 2].map(|i| f[i] * t + b[i] * (1. - t));
        [c[0], c[1], c[2], f32::from(x < 100)]
    })
}

#[test]
fn edge_details_are_what_the_colours_say() {
    let values = |r: f64| vec![number(25, r), off(11)];
    // Five steps of four pixels, exactly.
    let input = before(|x, _| match x {
        ..92 => 1.,
        108.. => 0.,
        _ => 1. - ((x - 92) / 4 + 1) as f32 / 5.,
    });
    let Some(out) = draw(SOFT, values(10.), &input, &[]) else {
        return;
    };
    let want = [
        204., 204., 204., 204., 152., 152., 152., 152., 100., 100., 100., 100., 49., 49., 49., 49.,
        0.,
    ];
    assert_alphas(&out, [92, 30], &want, 4., "steps");
    // Threads across the edge, and nothing beyond the radius.
    let input = before(|x, y| f32::from(x < 100 || x < 120 && y % 10 < 2));
    let out = draw(SOFT, values(10.), &input, &[]).unwrap();
    assert!(out.get(107, 30)[3] > 0.98 && out.get(107, 35)[3] < 0.02);
    assert_eq!(out.get(112, 30)[3], 0.);
    // From a smaller picture too, where the radius is large.
    let out = draw(SOFT, values(24.), &input, &[]).unwrap();
    assert!(
        out.get(115, 30)[3] > 0.9 && out.get(115, 35)[3] < 0.05,
        "{:?}",
        out.get(115, 30)
    );
    // Where there is nothing to see it goes evenly from one side to the other.
    let out = draw(
        SOFT,
        values(10.),
        &Pixels::new(input.rect, |x, _| [0.5, 0.5, 0.5, f32::from(x < 100)]),
        &[],
    )
    .unwrap();
    assert_alphas(
        &out,
        [90, 30],
        &[
            225., 219., 207., 197., 186., 175., 165., 154., 143., 132., 122., 111.,
        ],
        17.,
        "flat",
    );
}

#[test]
fn the_edge_region_is_shown_over_the_layer() {
    let input = before(|x, _| f32::from(x < 100));
    let Some(out) = draw(SOFT, vec![number(25, 10.), on(26), off(11)], &input, &[]) else {
        return;
    };
    for (x, want) in [
        (80, [204., 64., 38.]),
        (95, [229., 229., 19.]),
        (105, [146., 146., 102.]),
        (120, [19., 19., 19.]),
    ] {
        let c = out.get(x, 30);
        assert!(
            (0..3).all(|i| (c[i] * 255. - want[i]).abs() < 2.) && c[3] == 1.,
            "{x}: {c:?}"
        );
    }
}

#[test]
fn smooth_rounds_corners_and_takes_what_is_thin() {
    // A square, and far from it a bar and a line.
    let input = Pixels::new(IRect::from_size(160, 200), |x, y| {
        let a =
            (60..120).contains(&x) && (60..120).contains(&y) || y == 180 || (10..18).contains(&y);
        [0.5, 0.5, 0.5, f32::from(a)]
    });
    let first =
        |out: &Pixels, y: i32| (0..160).find(|x| out.get(*x, y)[3] > 0.5).unwrap_or(160) - 60;
    for (smooth, corner, thick) in [
        (1., [0, 0, 0, 0], true),
        (24., [6, 3, 2, 1], true),
        (50., [14, 9, 7, 6], false),
    ] {
        let Some(out) = draw(SOFT, soft(vec![number(27, smooth)]), &input, &[]) else {
            return;
        };
        for (y, want) in corner.into_iter().enumerate() {
            let got = first(&out, 60 + y as i32);
            assert!(
                (got - want).abs() <= 1,
                "{smooth}, row {y}: {got}, not {want}"
            );
        }
        assert_eq!(
            out.get(50, 180)[3],
            f32::from(smooth < 4.),
            "a line, {smooth}"
        );
        assert_eq!(out.get(50, 14)[3] > 0.5, thick, "a bar, {smooth}");
    }
}

#[test]
fn an_edge_takes_the_colour_beside_it() {
    // The matte goes out over 40 pixels; from where it is under .92 on, all is blue.
    let input = Pixels::new(IRect::from_size(160, 60), |x, _| {
        let a = ((100. - x as f32 - 0.5) / 40.).clamp(0., 1.);
        if a >= 0.92 {
            [0.8, 0.2, 0.1, a]
        } else {
            [0., 0., 1., a]
        }
    });
    let straight = |out: &Pixels, x: i32| unpremultiply(out.get(x, 30));
    let Some(out) = draw(SOFT, vec![off(24)], &input, &[]) else {
        return;
    };
    for x in [64, 75, 90, 97] {
        let c = straight(&out, x);
        assert!((c[0] - 0.8).abs() < 0.02 && c[2] < 0.12, "{x}: {c:?}");
    }
    // (Where next to nothing is left the colours stay.)
    assert!(straight(&out, 98)[2] > 0.98);
    let half = draw(SOFT, vec![off(24), number(22, 50.)], &input, &[]).unwrap();
    let c = straight(&half, 80);
    assert!(
        (c[0] - 0.4).abs() < 0.02 && (c[2] - 0.55).abs() < 0.02,
        "{c:?}"
    );
    let map = draw(SOFT, vec![off(24), on(20)], &input, &[]).unwrap();
    assert_eq!(
        [40, 80, 120].map(|x| (map.get(x, 30)[0] * 255.).round()),
        [100., 255., 0.]
    );
}

#[test]
fn a_hard_matte_is_steadied_by_the_frames_beside_it() {
    let all = Pixels::new(IRect::from_size(64, 48), |_, _| [0.5, 0.5, 0.5, 1.]);
    let none = all.map(|[r, g, b, _]| [r, g, b, 0.]);
    for (amount, only_now, one_beside, both_beside) in [
        (25., 169., 43., 86.),
        (50., 128., 64., 128.),
        (100., 85., 85., 170.),
    ] {
        for (now, before, after, want) in [
            (&all, &none, &none, only_now),
            (&none, &all, &none, one_beside),
            (&none, &all, &all, both_beside),
        ] {
            let values = hard(vec![number(16, amount)]);
            let Some(out) = draw(HARD, values, now, &[(-1, before), (1, after)]) else {
                return;
            };
            assert_alphas(&out, [32, 24], &[want], 1.5, &format!("{amount}"));
        }
    }
    // Key Cleaner's: less the more they differ.
    let level = |a: f32| all.map(|[r, g, b, _]| [r, g, b, a]);
    let (now, near, far) = (level(0.5), level(0.6), level(1.));
    let values = vec![on(2)];
    let out = draw(CLEANER, values.clone(), &now, &[(-1, &near), (1, &near)]).unwrap();
    assert!(
        (0.55..0.57).contains(&out.get(32, 24)[3]),
        "{:?}",
        out.get(32, 24)
    );
    let out = draw(CLEANER, values, &now, &[(-1, &far), (1, &far)]).unwrap();
    assert!(
        (out.get(32, 24)[3] - 0.5).abs() < 0.04,
        "{:?}",
        out.get(32, 24)
    );
}

/// A disc of a texture that moves along with it.
fn ball(at: f32) -> Pixels {
    let mut rng = Rng(11);
    let noise: Vec<f32> = (0..64 * 64).map(|_| rng.within(0.2, 0.9) as f32).collect();
    Pixels::new(IRect::from_size(240, 100), move |x, y| {
        let (dx, dy) = (x as f32 + 0.5 - at, y as f32 + 0.5 - 50.);
        let d = (dx * dx + dy * dy).sqrt();
        let cell = |v: f32| ((v + 64.) / 4.) as usize % 64;
        let c = noise[cell(dy) * 64 + cell(dx)];
        [c, 0.8 * c, 0.5, (30.5 - d).clamp(0., 1.)]
    })
}

#[test]
fn motion_blur_follows_what_moves() {
    let (now, after) = (ball(110.), ball(120.));
    let values = hard(vec![on(8), number(9, 16.)]);
    let Some(out) = draw(HARD, values.clone(), &now, &[(1, &after)]) else {
        return;
    };
    // Ten pixels a frame, half of them while the shutter is open: 5 pixels wide, in the
    // middle of where the edge is.
    let edge: Vec<f32> = (132..148).map(|x| out.get(x, 50)[3]).collect();
    let width: f32 = edge.iter().map(|a| 4. * a * (1. - a)).sum::<f32>() * 1.5;
    let middle: f32 = 132. + edge.iter().sum::<f32>();
    assert!(
        (3.5..6.5).contains(&width) && (middle - 140.).abs() < 0.8,
        "{width} at {middle}: {edge:.2?}"
    );
    // Nothing moves up or down.
    assert!(out.get(110, 18)[3] < 0.1 && out.get(110, 22)[3] > 0.9);
    let still = draw(HARD, values, &now, &[(1, &now)]).unwrap();
    assert_alphas(&still, [138, 50], &[255., 255., 0.], 60., "still");
}

#[test]
fn other_frames_are_read_only_where_they_count() {
    for (name, values, want) in [
        (HARD, vec![], 2),
        (HARD, vec![number(16, 0.), off(8)], 0),
        (SOFT, vec![], 0),
        (SOFT, vec![(35, Value::Int(3))], 2),
        (SOFT, vec![(35, Value::Int(4)), number(29, 250.)], 6),
        (CLEANER, vec![], 0),
        (CLEANER, vec![on(2)], 2),
    ] {
        let instance = instance(name, values.clone());
        let p = EffectParams::new(&instance);
        let effect = builtin(name).effect();
        assert_eq!(
            effect.layer_dependencies(&p).len(),
            want,
            "{name} {values:?}"
        );
        assert_eq!(effect.varies_with_time(&p), want > 0, "{name} {values:?}");
    }
}
