//! Keying and generative effects, including nonzero ROI origins and scanline edges.
mod common;
use bae_effects::{Standalone, get};
use bae_gpu::wgpu::TextureFormat::{Rgba16Float, Rgba32Float};
use bae_model::{ParamKind, Value};
use bae_render::{EffectParams, IRect};
use common::*;

#[test]
fn matching_plate_clears_alpha_and_fade_only_cuts_along_the_wire() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(0, 0, 32, 24);
    let input = Pixels::new(rect, |_, _| [0.25, 0.25, 0.25, 0.5]);
    let matte = run(
        &gpu,
        Rgba16Float,
        builtin("ADBE Difference Matte2"),
        vec![(6, Value::Float(3.))],
        &input,
        rect,
        1.,
    );
    assert_eq!(matte.get(16, 12), [0.; 4]);
    let wire = run(
        &gpu,
        Rgba16Float,
        builtin("CC Simple Wire Removal"),
        vec![
            (1, Value::Vec2([16.5, 4.5])),
            (2, Value::Vec2([16.5, 20.5])),
            (3, Value::Int(1)),
            (4, Value::Float(4.)),
        ],
        &input,
        rect,
        1.,
    );
    assert_eq!(wire.get(16, 12), [0.; 4]);
    assert_eq!(wire.get(8, 12), input.get(8, 12));
}

#[test]
fn keying_definitions_match_the_ae_disk_ids() {
    let spill = builtin("ADBE Spill2").def();
    assert_eq!(
        spill.params.iter().map(|p| p.id).collect::<Vec<_>>(),
        [1, 1001, 2, 3, 4, 5, 6, 7, 8, 9]
    );
    assert_eq!(spill.param(2).unwrap().kind, ParamKind::GroupStart);
    assert_eq!(spill.param(9).unwrap().kind, ParamKind::GroupEnd);
    assert_eq!(
        builtin("ADBE PS Median").def().param(1).unwrap().default,
        Some(Value::Int(0))
    );
    assert_eq!(
        builtin("ADBE Linear Color Key2")
            .def()
            .param(3)
            .unwrap()
            .default,
        Some(color([0., 0., 1., 1.]))
    );
}

#[test]
fn blue_key_and_standard_spill_preserve_premultiplication() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(-2, 6, 20, 16);
    let input = Pixels::new(rect, |x, _| {
        if x < 8 {
            [0., 0., 0.5, 0.5]
        } else {
            [0.1, 0.5, 0.2, 0.5]
        }
    });
    let keyed = run(
        &gpu,
        Rgba16Float,
        builtin("ADBE Linear Color Key2"),
        vec![],
        &input,
        rect,
        1.,
    );
    assert_close(
        &keyed,
        &input.map(|c| if c[0] == 0. { [0.; 4] } else { c }),
        rect,
        0.001,
        "linear key",
    );
    // (With more green than blue in all: Standard goes by the whole layer.)
    let green = Pixels::new(rect, |x, y| {
        input.get(if x < 8 && y < 13 { 9 } else { x }, y)
    });
    let suppressed = run(
        &gpu,
        Rgba16Float,
        builtin("ADBE Spill2"),
        vec![],
        &green,
        rect,
        1.,
    );
    assert!(suppressed.get(10, 8)[1] < 0.5);
    assert_eq!(suppressed.get(10, 8)[3], 0.5);
}

/// Wide windows keep a histogram; the exact median of the window is the
/// reference. The legacy effect takes the pixels inside the layer only.
#[test]
fn wide_medians_match_sorting_the_window() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(-9, 4, 74, 55);
    let roi = IRect::new(-2, 10, 71, 49);
    // Levels of 8 bits, or anything; to 3 in 32 bpc.
    for (levels, float) in [(true, false), (false, false), (false, true)] {
        let input = Pixels::new(rect, |x, y| {
            let n = (x * 7919 + y * 104_729 + x * y * 31) as u32;
            let v = |factor: u32, shift: u32| {
                let v = (n.wrapping_mul(factor) >> shift) % 256;
                let v = if x < 20 { v / 9 } else { v };
                if levels {
                    v as f32 / 255.0
                } else {
                    (v as f32 + 0.37) / 256.3
                }
            };
            let top = if float { 3.0 } else { 1.0 };
            let a = [1.0, 0.5][(n >> 5) as usize % 2];
            [
                v(40_503, 7) * top * a,
                v(30_011, 9) * a,
                v(50_021, 11) * a,
                a,
            ]
        });
        for (name, inside) in [("ADBE PS Median", false), ("ADBE Median", true)] {
            for r in [4, 6, 11, 60] {
                let params = vec![(1, Value::Int(r.into())), (2, Value::Bool(true))];
                let got = run_depth(
                    &gpu,
                    Rgba32Float,
                    builtin(name),
                    params,
                    &input,
                    roi,
                    1.,
                    float,
                );
                let expected = Pixels::new(roi, |x, y| {
                    // Sorting is slow: some pixels, at every place in a tile.
                    if (x + 5 * y).rem_euclid(17) != 0 {
                        return got.get(x, y);
                    }
                    let c: [f32; 4] = std::array::from_fn(|ch| {
                        let mut v = Vec::new();
                        for y in y - r..=y + r {
                            for x in x - r..=x + r {
                                let in_layer =
                                    x >= rect.x0 && y >= rect.y0 && x < rect.x1 && y < rect.y1;
                                if !inside || in_layer {
                                    v.push(unpremultiply(input.get_clamped(x, y))[ch]);
                                }
                            }
                        }
                        let middle = v.len() / 2;
                        *v.select_nth_unstable_by(middle, f32::total_cmp).1
                    });
                    premultiply(c)
                });
                let tolerance = if levels {
                    0.00001
                } else {
                    // Half a level.
                    0.002
                };
                assert_close(
                    &got,
                    &expected,
                    roi,
                    tolerance,
                    &format!("{name} {r} {levels} {float}"),
                );
            }
        }
    }
}

/// Tiles start at the first row of a band.
#[test]
fn a_wide_median_in_bands_is_the_same() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(640, 400);
    let input = test_image(rect).upload(&gpu, Rgba16Float);
    let fx = builtin("ADBE Dust & Scratches");
    let instance = instance("ADBE Dust & Scratches", vec![(1, Value::Int(255))]);
    let p = EffectParams {
        layer_bounds: rect,
        ..EffectParams::new(&instance)
    };
    let effect = fx.effect();
    let bands =
        bae_render::testing::render_effect(&gpu, effect.as_ref(), &p, &input, rect).unwrap();
    let mut target = bae_effects::Standalone::new(gpu.clone(), Rgba16Float);
    let whole = fx.render(&mut target, &p, &input, rect).unwrap();
    target.finish().unwrap();
    assert_close(
        &Pixels::download(&gpu, &bands),
        &Pixels::download(&gpu, &whole),
        rect,
        0.,
        "bands",
    );
}

#[test]
fn median_selects_each_channel_across_workgroups() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(-3, 1, 67, 14);
    let roi = IRect::new(1, 3, 64, 12);
    let input = Pixels::new(rect, |x, y| {
        let n = (x + 8 + y * 5) as u32;
        let v = |factor| ((n * factor) % 255u32) as f32 / 127.0;
        [v(37) - 0.9, 1.5 + v(19), v(83), 1.0]
    });
    for r in [1, 3] {
        let got = run(
            &gpu,
            Rgba32Float,
            builtin("ADBE PS Median"),
            vec![(1, Value::Int(r.into()))],
            &input,
            roi,
            1.,
        );
        let expected = Pixels::new(roi, |x, y| {
            std::array::from_fn(|ch| {
                let mut v = Vec::new();
                for dy in -r..=r {
                    for dx in -r..=r {
                        v.push(input.get_clamped(x + dx, y + dy)[ch]);
                    }
                }
                v.sort_by(f32::total_cmp);
                v[v.len() / 2]
            })
        });
        assert_close(&got, &expected, roi, 0.000001, "median");
    }
}

#[test]
fn choker_full_gray_softness_preserves_the_alpha_whatever_the_choke() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(16, 16);
    // (AE 26.2.1: the levels then go from 0 to 1 at any Choke.)
    for (radius, choke, alpha, expected) in
        [(8., 0., 0., 0.), (0., 51., 0.5, 0.5), (0., -127., 0.2, 0.2)]
    {
        let input = Pixels::new(rect, |_, _| [alpha; 4]);
        let got = run(
            &gpu,
            Rgba32Float,
            builtin("ADBE Matte Choker"),
            vec![
                (1, Value::Float(radius)),
                (2, Value::Float(choke)),
                (3, Value::Float(1.)),
            ],
            &input,
            rect,
            1.,
        );
        assert!((got.get(8, 8)[3] - expected).abs() < 1e-6);
    }
}

/// Matte Choker across a vertical edge at 60, and beside the layer's borders, at 16
/// bpc in AE 26.2.1 (of 255).
#[test]
fn matte_choker_softens_twice_then_sets_the_levels() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(200, 20);
    let choke = |stays: &dyn Fn(i32) -> bool, params: &[(u32, f64)]| {
        let input = Pixels::new(rect, |x, _| {
            if stays(x) {
                [0.5, 0.2, 0.1, 1.]
            } else {
                [0.; 4]
            }
        });
        let params = params.iter().map(|&(id, v)| (id, Value::Float(v)));
        let fx = builtin("ADBE Matte Choker");
        run(&gpu, Rgba32Float, fx, params.collect(), &input, rect, 1.)
    };
    let full = [(2, 0.), (3, 1.)];
    let edge = |x: i32| x >= 60;
    let rim = |x: i32| x < 4 || (9..14).contains(&x) || (60..120).contains(&x) || x >= 197;
    let check = |out: Pixels, tolerance: f32, want: &[(i32, f32)]| {
        for &(x, want) in want {
            let c = out.get(x, 10);
            let near = (255. * c[3] - want).abs() < tolerance;
            assert!(near, "at {x}: {}, AE {want}", 255. * c[3]);
            // Its own colour where the layer had one, else black.
            let red = if x >= 60 { 0.5 * c[3] } else { c[0] };
            assert!((c[0] - red).abs() < 1e-3);
        }
    };
    let soft = |v| [(1, v), full[0], full[1]];
    check(
        choke(&edge, &soft(1.)),
        0.3,
        &[(57, 0.), (58, 8.2), (59, 66.7), (60, 188.3), (61, 246.8)],
    );
    check(
        choke(&edge, &soft(4.)),
        0.3,
        &[(57, 13.5), (58, 44.1), (59, 96.4), (60, 158.6), (62, 241.5)],
    );
    check(
        choke(&edge, &soft(6.)),
        0.5,
        &[(55, 6.1), (57, 35.8), (59, 105.9), (60, 149.1), (64, 248.9)],
    );
    check(
        choke(&edge, &soft(20.)),
        0.5,
        &[
            (50, 14.5),
            (55, 58.8),
            (59, 119.2),
            (62, 167.9),
            (70, 244.9),
        ],
    );
    check(
        choke(&rim, &soft(4.)),
        0.3,
        &[
            (0, 251.8),
            (1, 240.1),
            (3, 158.6),
            (4, 96.4),
            (8, 96.4),
            (198, 205.6),
            (199, 233.8),
        ],
    );
    check(choke(&edge, &[]), 1., &[(60, 0.), (61, 173.), (62, 255.)]);
    check(
        choke(&edge, &[(4, 4.), (5, -45.), (6, 0.25)]),
        1.,
        &[(58, 0.), (59, 30.9), (60, 122.6), (61, 242.1)],
    );
    // A second step that only chokes, once and twice.
    let then = |more: &[(u32, f64)]| choke(&edge, &[&soft(4.), more].concat());
    check(
        then(&[(5, -45.), (6, 0.25)]),
        0.5,
        &[(57, 0.), (58, 50.7), (59, 156.6), (60, 255.)],
    );
    check(
        then(&[(5, 60.), (6, 0.1), (7, 2.)]),
        1.,
        &[(61, 0.), (62, 243.8), (63, 255.)],
    );
    let out = choke(&edge, &[(1, 6.), (2, -75.), (3, 0.18)]);
    assert_eq!(out.get(59, 10), [0., 0., 0., 1.]);
    check(out, 1.5, &[(55, 0.), (57, 81.6), (58, 167.9), (59, 255.)]);
}

#[test]
fn choker_tile_and_cell_evolution_are_repeatable() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(-10, -6, 82, 44);
    let roi = IRect::new(2, 1, 61, 37);
    let input = test_image(rect);
    let choker = builtin("ADBE Matte Choker");
    let stages = vec![
        (4, Value::Float(5.)),
        (5, Value::Float(-30.)),
        (7, Value::Int(2)),
    ];
    let full = run(&gpu, Rgba16Float, choker, stages.clone(), &input, rect, 1.);
    let tile = run(&gpu, Rgba16Float, choker, stages, &input, roi, 1.);
    assert_close(&full, &tile, roi, 0.003, "repeated choker ROI");
    let cells = builtin("ADBE Cell Pattern");
    let render = |angle| {
        run(
            &gpu,
            Rgba32Float,
            cells,
            vec![
                (13, Value::Float(angle)),
                (15, Value::Bool(true)),
                (16, Value::Float(2.)),
                (17, Value::Int(7)),
            ],
            &input,
            rect,
            1.,
        )
    };
    let start = render(0.);
    assert_close(&start, &render(720.), rect, 0.0001, "cell cycle");
    assert!(max_diff(&start, &render(95.), rect).0 > 0.05);
}

#[test]
fn cell_pattern_tiling_and_contrast() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(256, 128);
    let input = Pixels::new(rect, |_, _| [0., 0., 0., 1.]);
    let cells = builtin("ADBE Cell Pattern");
    // Enough cells for their statistics.
    let whole = IRect::from_size(960, 540);
    let layer = Pixels::new(whole, |_, _| [0., 0., 0., 1.]);
    let image = run(&gpu, Rgba32Float, cells, vec![], &layer, whole, 1.);
    let count = image.data.len() as f32;
    let mean = image.data.iter().map(|p| p[0]).sum::<f32>() / count;
    let variance = image
        .data
        .iter()
        .map(|p| (p[0] - mean).powi(2))
        .sum::<f32>()
        / count;
    // AE's default on this frame measures 215.6 ± 30.4 (8-bit levels).
    assert!((mean * 255. - 215.6).abs() < 3.);
    assert!((variance.sqrt() * 255. - 30.4).abs() < 3.);
    let tiled = run(
        &gpu,
        Rgba32Float,
        cells,
        vec![
            (6, Value::Float(12.)),
            (9, Value::Bool(true)),
            (10, Value::Int(3)),
            (11, Value::Int(4)),
        ],
        &input,
        rect,
        1.,
    );
    for y in 0..80 {
        for x in 0..220 {
            let c = tiled.get(x, y)[0];
            assert!((tiled.get(x + 36, y)[0] - c).abs() < 0.0001);
            assert!((tiled.get(x, y + 48)[0] - c).abs() < 0.0001);
        }
    }
}

/// AE 26.2.1 on 960 x 540 with cells of 24 px: what is set, then the mean, the
/// standard deviation and the correlation at 1, 2, 4, 8 and 16 px. AE's sites
/// are elsewhere (its random numbers are not public), so its frames are not
/// comparable pixel by pixel; so many cells have the same statistics whatever
/// the numbers.
type CellStatistics = (&'static [(u32, f64)], f64, f64, [f64; 5]);
#[rustfmt::skip]
const CELL_STATISTICS_AE: &[CellStatistics] = &[
    (&[(1, 1.)], 0.8472, 0.1175, [0.986, 0.948, 0.822, 0.479, -0.005]),
    (&[(1, 2.)], 0.2319, 0.1797, [0.974, 0.907, 0.696, 0.230, -0.026]),
    (&[(1, 3.)], 0.5231, 0.2210, [0.980, 0.939, 0.843, 0.656, 0.332]),
    (&[(1, 4.)], 0.5089, 0.2815, [0.979, 0.937, 0.842, 0.654, 0.321]),
    (&[(1, 7.)], 0.8506, 0.2378, [0.846, 0.592, 0.239, 0.011, -0.026]),
    (&[(1, 8.)], 0.2489, 0.1787, [0.972, 0.897, 0.655, 0.098, -0.119]),
    (&[(1, 9.)], 0.5230, 0.2222, [0.979, 0.935, 0.837, 0.650, 0.328]),
    (&[(1, 10.)], 0.5090, 0.2824, [0.979, 0.935, 0.838, 0.651, 0.319]),
    (&[(1, 12.)], 0.5045, 0.0729, [0.990, 0.963, 0.871, 0.611, 0.207]),
    (&[(1, 13.)], 0.7490, 0.2392, [0.989, 0.959, 0.858, 0.565, 0.065]),
    (&[(3, 300.), (4, 2.)], 0.7210, 0.1547, [0.987, 0.951, 0.821, 0.445, -0.062]),
    (&[(3, 300.), (4, 3.)], 0.5787, 0.2794, [0.979, 0.926, 0.762, 0.372, -0.086]),
    (&[(3, 50.)], 0.9246, 0.0588, [0.986, 0.948, 0.822, 0.479, -0.005]),
    (&[(1, 2.), (3, 300.)], 0.5834, 0.3453, [0.957, 0.848, 0.552, 0.113, 0.002]),
    (&[(5, 0.5)], 0.8684, 0.0896, [0.980, 0.926, 0.752, 0.334, 0.087]),
    (&[(5, 1.5)], 0.8226, 0.1482, [0.990, 0.961, 0.864, 0.584, 0.076]),
    (&[(13, 200.), (17, 35.)], 0.8470, 0.1185, [0.986, 0.949, 0.824, 0.488, 0.019]),
    (&[(1, 3.), (3, 300.)], 0.5230, 0.2233, [0.973, 0.926, 0.829, 0.643, 0.325]),
    (&[(1, 13.), (3, 50.)], 0.8749, 0.1213, [0.989, 0.959, 0.857, 0.566, 0.070]),
];

#[test]
fn cell_pattern_statistics_match_ae() {
    let Some(gpu) = context() else { return };
    let (w, h) = (960_usize, 540_usize);
    let rect = IRect::from_size(960, 540);
    let input = Pixels::new(rect, |_, _| [0., 0., 0., 1.]);
    let mut off = Vec::new();
    for (set, mean, spread, correlation) in CELL_STATISTICS_AE {
        let mut params = vec![(6, Value::Float(24.))];
        params.extend(set.iter().map(|(id, v)| {
            let whole = matches!(id, 1 | 4 | 17);
            (
                *id,
                if whole {
                    Value::Int(*v as i64)
                } else {
                    Value::Float(*v)
                },
            )
        }));
        let cells = builtin("ADBE Cell Pattern");
        let image = run(&gpu, Rgba32Float, cells, params, &input, rect, 1.);
        let gray: Vec<f64> = image.data.iter().map(|p| f64::from(p[0])).collect();
        let n = gray.len() as f64;
        let m = gray.iter().sum::<f64>() / n;
        let variance = gray.iter().map(|v| (v - m).powi(2)).sum::<f64>() / n;
        let at = |x: usize, y: usize| gray[y * w + x] - m;
        let far = [1, 2, 4, 8, 16].map(|by| {
            let across = (0..h).flat_map(|y| (0..w - by).map(move |x| (x, y)));
            let down = (0..h - by).flat_map(|y| (0..w).map(move |x| (x, y)));
            let count = (h * (w - by) + w * (h - by)) as f64;
            let sum = across.map(|(x, y)| at(x, y) * at(x + by, y)).sum::<f64>()
                + down.map(|(x, y)| at(x, y) * at(x, y + by)).sum::<f64>();
            sum / count / variance
        });
        let apart = far.iter().zip(correlation).map(|(a, b)| (a - b).abs());
        let apart = apart.fold(0., f64::max);
        if (m - mean).abs() > 0.03 || (variance.sqrt() - spread).abs() > 0.01 || apart > 0.06 {
            off.push(format!(
                "{set:?}: mean {m:.3} / {mean}, spread {:.3} / {spread}, {far:.2?} / {correlation:.2?}",
                variance.sqrt()
            ));
        }
    }
    assert!(off.is_empty(), "{}", off.join("\n"));
}

/// Plates run into each other over 1 / (10 + 4.5 x slider / 100) of a cell (AE
/// 26.2.1; the slider is their sharpness): pattern, slider, and how alike
/// neighbours are in AE's frame of 960 x 540 with cells of 24 px, which is 0.979
/// whatever the slider where the edges do not follow it.
#[test]
fn plates_are_sharper_the_higher_the_slider() {
    let Some(gpu) = context() else { return };
    let (w, h) = (960_usize, 540_usize);
    let rect = IRect::from_size(960, 540);
    let input = Pixels::new(rect, |_, _| [0., 0., 0., 1.]);
    let mut off = Vec::new();
    for (pattern, slider, alike) in [
        (3, 0., 0.985),
        (3, 1200., 0.960),
        (4, 25., 0.983),
        (4, 1200., 0.960),
        (9, 1200., 0.958),
        (10, 0., 0.984),
        (10, 300., 0.971),
        (10, 1200., 0.959),
    ] {
        let params = vec![
            (1, Value::Int(pattern)),
            (3, Value::Float(slider)),
            (6, Value::Float(24.)),
        ];
        let cells = builtin("ADBE Cell Pattern");
        let image = run(&gpu, Rgba32Float, cells, params, &input, rect, 1.);
        let gray: Vec<f64> = image.data.iter().map(|p| f64::from(p[0])).collect();
        let mean = gray.iter().sum::<f64>() / gray.len() as f64;
        let spread = gray.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / gray.len() as f64;
        let across = (0..h).flat_map(|y| (1..w).map(move |x| (y * w + x, 1)));
        let down = (1..h).flat_map(|y| (0..w).map(move |x| (y * w + x, w)));
        let (mut sum, mut count) = (0., 0.);
        for (at, by) in across.chain(down) {
            sum += (gray[at] - mean) * (gray[at - by] - mean);
            count += 1.;
        }
        let ours = sum / count / spread;
        eprintln!("pattern {pattern} at {slider}: {ours:.4}, AE {alike}");
        if (ours - alike).abs() > 0.004 {
            off.push(format!(
                "pattern {pattern} at {slider}: {ours:.4}, AE {alike}"
            ));
        }
    }
    assert!(off.is_empty(), "{}", off.join("\n"));
}

#[test]
fn screen_colour_removes_green_and_preserves_red() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(2, 3, 16, 9);
    let input = Pixels::new(rect, |x, _| {
        if x < 8 {
            [0., 1., 0., 1.]
        } else {
            [0.5, 0., 0., 0.5]
        }
    });
    let out = run(
        &gpu,
        Rgba32Float,
        builtin("Keylight 906"),
        vec![(4, color([0., 1., 0., 1.]))],
        &input,
        rect,
        1.,
    );
    assert_eq!(out.get(4, 4), [0.; 4]);
    assert_eq!(out.get(12, 4), [0.5, 0., 0., 0.5]);
}

/// Extract's alpha at 8 and at 16 bpc, of 255, as AE 26.2.1 has it: softness goes
/// on outside of the points, and luminance is that of Rec. 601 in whole steps.
#[test]
fn extract_softens_outside_of_its_points() {
    let Some(gpu) = context() else { return };
    let red = |v: i32| [v, 90, 30];
    let grey = |v: i32| [v; 3];
    let soft = [2, 60, 200, 40, 40, 0];
    let turned = [2, 60, 200, 1, 7, 1];
    let hard = [1, 60, 200, 0, 0, 0];
    let crossed = [1, 200, 60, 30, 50, 0];
    let cases = [
        (soft, red(20), [0., 0.]),
        (soft, red(21), [6., 6.39]),
        (soft, red(40), [127., 127.5]),
        (soft, red(59), [248., 248.64]),
        (soft, red(60), [255., 255.]),
        (soft, red(200), [255., 255.]),
        (soft, red(210), [191., 191.25]),
        (soft, red(230), [63., 63.75]),
        (soft, red(240), [0., 0.]),
        (turned, red(59), [255., 253.02]),
        (turned, red(60), [0., 0.]),
        (turned, red(201), [37., 36.55]),
        (turned, red(210), [255., 255.]),
        (hard, [100, 32, 96], [255., 0.]),
        (hard, [100, 48, 12], [0., 0.]),
        (hard, [200, 228, 60], [255., 0.]),
        (crossed, grey(59), [0., 0.]),
        (crossed, grey(60), [255., 255.]),
        (crossed, grey(64), [234., 234.6]),
        (crossed, grey(108), [10., 10.2]),
        (crossed, grey(190), [0., 0.]),
    ];
    for (p, c, want) in cases {
        let mut params = vec![(2, Value::Int(p[0])), (7, Value::Bool(p[5] == 1))];
        params.extend((3..7).map(|id| (id, Value::Float(p[id as usize - 2] as f64))));
        for (deep, want) in [(false, want[0]), (true, want[1])] {
            let got = keyed(&gpu, "ADBE Extract", &params, c, deep)[3];
            assert!((got - want).abs() < 0.15, "{c:?} {deep}: {got}, not {want}");
        }
    }
}

/// What an effect makes of one opaque colour at 8 or 16 bpc, premultiplied, all
/// of it in 255ths.
fn keyed(
    gpu: &std::sync::Arc<bae_gpu::GpuContext>,
    name: &str,
    params: &[(u32, Value)],
    c: [i32; 3],
    sixteen_bpc: bool,
) -> [f32; 4] {
    keyed_thin(gpu, name, params, c, 255, sixteen_bpc)
}

/// [`keyed`] of a colour with this alpha, of 255.
fn keyed_thin(
    gpu: &std::sync::Arc<bae_gpu::GpuContext>,
    name: &str,
    params: &[(u32, Value)],
    c: [i32; 3],
    alpha: i32,
    sixteen_bpc: bool,
) -> [f32; 4] {
    let rect = IRect::from_size(4, 4);
    let a = alpha as f32 / 255.;
    let [r, g, b] = c.map(|v| a * v as f32 / 255.);
    let input = Pixels::new(rect, |_, _| [r, g, b, a]).upload(gpu, Rgba16Float);
    let inst = instance(name, params.to_vec());
    let p = EffectParams {
        sixteen_bpc,
        ..EffectParams::new(&inst)
    };
    let mut target = Standalone::new(gpu.clone(), Rgba16Float);
    let out = get(name).unwrap().render(&mut target, &p, &input, rect);
    let out = out.unwrap();
    target.finish().unwrap();
    Pixels::download(gpu, &out).get(1, 1).map(|v| 255. * v)
}

/// The old Spill Suppressor brings one channel down to one other (AE 26.2.1).
#[test]
fn spill_suppressor_lowers_one_channel() {
    let Some(gpu) = context() else { return };
    for (key, amount, c, want) in [
        ([0., 1., 0.], 100., [127, 231, 174], [127., 127., 174.]),
        ([0., 1., 0.], 100., [191, 46, 95], [191., 46., 95.]),
        ([0., 1., 1.], 100., [20, 60, 160], [20., 20., 160.]),
        ([0., 0., 1.], 60., [20, 60, 160], [20., 60., 100.]),
        ([0., 0., 1.], 60., [191, 46, 95], [191., 46., 65.]),
        ([1., 0., 1.], 100., [20, 60, 160], [20., 60., 60.]),
        ([1., 1., 1.], 100., [200, 90, 40], [40., 90., 40.]),
        ([0., 1., 0.], 200., [100, 150, 60], [100., 50., 60.]),
    ] {
        let params = [
            (1, color([key[0], key[1], key[2], 1.])),
            (3, Value::Float(amount)),
        ];
        let got = keyed(&gpu, "ADBE Spill Suppressor", &params, c, false);
        let near = (0..3).all(|k| (got[k] - want[k]).abs() < 0.2);
        assert!(
            near && got[3] == 255.,
            "{key:?} {c:?}: {got:?}, not {want:?}"
        );
    }
}

/// Color Difference Key's views and what stays, at 8 bpc as AE 26.2.1 has them:
/// the key colour's hue is turned to blue (or, for Faster, its strongest
/// channel), partial A is then the red, B what blue leaves.
#[test]
fn color_difference_turns_the_key_to_blue() {
    let Some(gpu) = context() else { return };
    let view = |id: i64, faster: bool, more: &[(u32, f64)], c| {
        let mut params = vec![
            (2, Value::Int(id)),
            (3, color([0.1, 0.3, 0.7, 1.])),
            (4, Value::Int(if faster { 1 } else { 2 })),
        ];
        params.extend(more.iter().map(|(id, v)| (*id, Value::Float(*v))));
        keyed(&gpu, "ADBE Color Difference Key", &params, c, false)
    };
    for (c, accurate, faster) in [
        ([131, 13, 105], [131., 189., 223.], [131., 150., 204.]),
        ([196, 0, 209], [209., 103., 228.], [196., 46., 207.]),
        ([0, 190, 163], [0., 65., 65.], [0., 92., 92.]),
        ([242, 216, 26], [196., 229., 249.], [242., 229., 254.]),
    ] {
        for (i, id) in [2, 4, 6].into_iter().enumerate() {
            let got = [view(id, false, &[], c)[0], view(id, true, &[], c)[0]];
            let want = [accurate[i], faster[i]];
            let near = (0..2).all(|k| (got[k] - want[k]).abs() < 0.2);
            assert!(near, "{c:?} in view {id}: {got:?}, not {want:?}");
        }
        // Final Output; the menu's divider is the picture.
        let out = view(8, false, &[], c);
        assert!(
            (out[3] - accurate[2]).abs() < 0.2
                && (out[0] - c[0] as f32 * out[3] / 255.).abs() < 0.2
        );
        assert!((view(9, false, &[], c)[1] - c[1] as f32).abs() < 0.2);
    }
    // Black and white in, gamma, black and white out of A; then crossed points.
    let levels = [(5, 60.), (6, 180.), (7, 2.), (8, 30.), (9, 220.)];
    let crossed = [(5, 200.), (6, 100.)];
    for (c, a, stays, step) in [
        ([131, 13, 105], 176., 223., 0.),
        ([0, 190, 163], 30., 112., 0.),
        ([196, 0, 209], 220., 227., 255.),
    ] {
        assert!((view(3, true, &levels, c)[0] - a).abs() < 0.2, "{c:?}");
        assert!((view(8, true, &levels, c)[3] - stays).abs() < 0.2, "{c:?}");
        assert!((view(3, true, &crossed, c)[0] - step).abs() < 0.2, "{c:?}");
    }
}

/// Advanced Spill Suppressor's Standard takes green where the layer has more of it
/// than of blue on the whole, else blue, down to the mean of the other two (AE
/// 26.2.1); transparent pixels do not count.
#[test]
fn standard_spill_goes_by_the_whole_layer() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(60, 40);
    let most = |other: [f32; 4]| {
        let input = Pixels::new(rect, |x, y| {
            if x < 20 {
                [0.4, 0.8, 0.6, 1.]
            } else if y < 20 {
                other
            } else {
                [0.; 4]
            }
        });
        let fx = builtin("ADBE Spill2");
        let part = IRect::new(4, 4, 12, 12);
        let whole = run(&gpu, Rgba32Float, fx, vec![], &input, rect, 1.).get(8, 8);
        let part = run(&gpu, Rgba32Float, fx, vec![], &input, part, 1.).get(8, 8);
        assert_eq!(whole, part);
        whole
    };
    for (other, want) in [
        ([0.2, 0.3, 0.2, 1.], [0.4, 0.5, 0.6, 1.]),
        ([0.2, 0.2, 0.9, 1.], [0.4, 0.8, 0.6, 1.]),
        ([0.9, 0.1, 0.4, 1.], [0.4, 0.8, 0.6, 1.]),
    ] {
        let got = most(other);
        let near = got.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.002);
        assert!(near, "{other:?}: {got:?}, not {want:?}");
    }
    // Blue, too, to the mean of the others.
    let input = Pixels::new(rect, |_, _| [0.2, 0.4, 0.9, 1.]);
    let blue = run(
        &gpu,
        Rgba32Float,
        builtin("ADBE Spill2"),
        vec![],
        &input,
        rect,
        1.,
    );
    assert!((blue.get(8, 8)[2] - 0.3).abs() < 0.002);
}

/// Difference Matte by the square of the distance to its plate, and under the old
/// effects' feather, as AE 26.2.1 (what stays, of 255).
#[test]
fn difference_matte_goes_by_the_square_of_the_distance() {
    use bae_model::PrimPath;
    use bae_render::effect::LayerDependency;
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(40, 30);
    let of = |c: [i32; 3]| {
        let [r, g, b] = c.map(|v| v as f32 / 255.);
        [r, g, b, 1.]
    };
    let matte = |input: &Pixels, plate: [i32; 3], params: [f64; 3]| {
        let layer = PrimPath::new("/comps/main/layers/b").unwrap();
        let mut all = vec![(1, Value::Int(3)), (2, Value::PrimRef(layer.clone()))];
        all.extend((4..7).zip(params.map(Value::Float)));
        let inst = instance("ADBE Difference Matte2", all);
        let p = EffectParams {
            layer_bounds: rect,
            ..EffectParams::new(&inst)
        };
        let mut target = Standalone::new(gpu.clone(), Rgba32Float);
        let plate = Pixels::new(rect, |_, _| of(plate)).upload(&gpu, Rgba32Float);
        let dependency = LayerDependency::source(layer, p.comp_time);
        target.set_effect_inputs(vec![(dependency, plate)], vec![]);
        let input = input.upload(&gpu, Rgba32Float);
        let fx = builtin("ADBE Difference Matte2");
        let out = fx.render(&mut target, &p, &input, rect).unwrap();
        target.finish().unwrap();
        Pixels::download(&gpu, &out).map(|c| c.map(|v| 255. * v))
    };
    for (c, wants) in [
        ([131, 13, 105], [255., 170., 56., 42., 0.]),
        ([65, 196, 131], [255., 39., 13., 16., 0.]),
        ([131, 131, 65], [0., 0., 0., 2., 0.]),
        ([196, 0, 209], [255., 255., 162., 105., 223.]),
    ] {
        let input = Pixels::new(rect, |_, _| of(c));
        let settings = [[15., 0.], [15., 20.], [15., 60.], [0., 100.], [40., 20.]];
        for ([tolerance, softness], want) in settings.into_iter().zip(wants) {
            let out = matte(&input, [100, 150, 60], [tolerance, softness, 0.]);
            let got = out.get(20, 15)[0];
            // (AE rounds down.)
            let near = (-0.5..1.5).contains(&(got - want));
            assert!(near, "{c:?} {tolerance} {softness}: {got}, AE {want}");
        }
    }
    // Beside an edge, blurred over 3: 0.378 and 0.170 of the white are there.
    let input = Pixels::new(rect, |x, _| if x < 20 { [1.; 4] } else { [0., 0., 0., 1.] });
    let out = matte(&input, [0; 3], [0., 100., 3.]);
    for (x, share) in [(20, 0.3776f32), (21, 0.1698), (22, 0.0459), (23, 0.)] {
        let want = 255. * 1.5 * share * share;
        let got = out.get(x, 15)[0];
        assert!((got - want).abs() < 0.4, "{x}: {got}, not {want}");
    }
}

/// Advanced Spill Suppressor's Ultra at 16 bpc, of 255, as AE 26.2.1 has it.
#[test]
fn ultra_spill_goes_by_the_distance_to_the_key() {
    let Some(gpu) = context() else { return };
    let green = [0., 1., 0., 1.];
    let colours = [[65, 196, 131], [131, 255, 0], [26, 92, 163], [196, 65, 33]];
    // Key, a control and its value, and what comes of the colours.
    for (key, control, amount, want) in [
        (
            green,
            4,
            50.,
            [
                [130.8, 169.8, 196.8],
                [248.7, 208.1, 117.7],
                [26., 92., 163.],
                [196., 65., 33.],
            ],
        ),
        (
            [0.1, 0.3, 0.7, 1.],
            4,
            50.,
            [
                [74.5, 195.3, 109.8],
                [131., 255., 0.],
                [66.3, 89., 73.6],
                [196., 65., 33.],
            ],
        ),
        (
            green,
            4,
            20.,
            [
                [128.2, 170.8, 194.2],
                [238.1, 212.4, 107.1],
                [26., 92., 163.],
                [196., 65., 33.],
            ],
        ),
        (
            green,
            5,
            20.,
            [
                [108.8, 174.1, 219.3],
                [255., 205.4, 0.],
                [26., 92., 163.],
                [196., 65., 33.],
            ],
        ),
        (
            green,
            5,
            80.,
            [
                [150.4, 166., 176.8],
                [225.6, 209.4, 173.2],
                [54.9, 87.5, 122.5],
                [157.5, 74.3, 54.],
            ],
        ),
        (
            green,
            6,
            0.,
            [
                [117.8, 176.3, 170.6],
                [222.5, 215.9, 117.7],
                [26., 92., 163.],
                [196., 65., 33.],
            ],
        ),
        (
            green,
            6,
            100.,
            [
                [147.1, 161.6, 229.6],
                [255., 198.4, 117.7],
                [26.4, 91.7, 165.2],
                [196., 65., 33.],
            ],
        ),
        (
            green,
            7,
            100.,
            [
                [157., 156.7, 249.5],
                [255., 186.3, 117.7],
                [26., 92., 163.],
                [196., 65., 33.],
            ],
        ),
        (
            green,
            1001,
            50.,
            [
                [97.9, 182.9, 163.9],
                [189.9, 231.6, 58.9],
                [26., 92., 163.],
                [196., 65., 33.],
            ],
        ),
    ] {
        let params = [
            (1, Value::Int(2)),
            (3, color(key)),
            (control, Value::Float(amount)),
        ];
        for (c, want) in colours.into_iter().zip(want) {
            let got = keyed(&gpu, "ADBE Spill2", &params, c, true);
            let near = (0..3).all(|k| (got[k] - want[k]).abs() < 0.4);
            assert!(
                near,
                "{key:?} {control} {amount} {c:?}: {got:?}, not {want:?}"
            );
        }
    }
    // Luma Correction, on what is translucent only.
    let params = [(1, Value::Int(2)), (8, Value::Float(50.))];
    for (alpha, c, want) in [
        (255, [65, 196, 131], [130.8, 169.8, 196.8]),
        (224, [124, 177, 65], [175.8, 151.4, 118.1]),
        (224, [99, 99, 99], [87.5; 3]),
        (128, [105, 170, 190], [98.2, 139.7, 170.]),
        (128, [163, 163, 52], [159.3, 124.5, 67.8]),
    ] {
        let got = keyed_thin(&gpu, "ADBE Spill2", &params, c, alpha, true);
        let near = (0..3).all(|k| (got[k] * 255. / alpha as f32 - want[k]).abs() < 0.5);
        assert!(near, "{c:?} {alpha}: {got:?}, not {want:?}");
    }
}

/// Color Range at 8 bpc, the alpha AE 26.2.1 leaves of colours: by Lab, YUV and RGB,
/// all in whole levels, an odd softness not the same on both sides.
#[test]
fn color_range_counts_in_whole_levels() {
    let Some(gpu) = context() else { return };
    // Color Space; Fuzziness, then Min and Max of each channel; colours and alphas.
    let limits = [40, 70, 180, 118, 150, 95, 175];
    for (space, limits, cases) in [
        (
            1,
            limits,
            [
                ([52, 0, 72], 222),
                ([242, 157, 177], 148),
                ([157, 98, 163], 25),
                ([137, 170, 33], 126),
                ([46, 78, 118], 0),
            ],
        ),
        (
            1,
            [150, 127, 127, 127, 127, 127, 127],
            [
                ([118, 0, 111], 115),
                ([13, 65, 209], 131),
                ([131, 170, 0], 144),
                ([235, 59, 190], 137),
                ([92, 98, 92], 0),
            ],
        ),
        (
            2,
            limits,
            [
                ([131, 78, 235], 184),
                ([0, 163, 33], 248),
                ([59, 72, 7], 66),
                ([98, 209, 229], 153),
                ([52, 98, 118], 0),
            ],
        ),
        (
            2,
            [3, 50, 200, 90, 170, 90, 170],
            [
                ([209, 92, 255], 128),
                ([124, 196, 255], 32),
                ([150, 65, 222], 224),
                ([65, 137, 183], 32),
                ([216, 170, 255], 0),
            ],
        ),
        (
            3,
            limits,
            [
                ([203, 111, 150], 170),
                ([78, 98, 98], 128),
                ([196, 85, 92], 245),
                ([163, 163, 177], 55),
                ([144, 131, 157], 0),
            ],
        ),
        (
            3,
            [20, 0, 90, 60, 128, 128, 200],
            [
                ([39, 92, 124], 20),
                ([52, 137, 137], 103),
                ([26, 105, 216], 235),
                ([72, 92, 124], 20),
                ([46, 105, 177], 0),
            ],
        ),
    ] {
        let mut params = vec![(3, Value::Int(space))];
        params.extend(
            [2, 4, 5, 6, 7, 8, 9]
                .into_iter()
                .zip(limits.map(|v| Value::Float(f64::from(v)))),
        );
        for (c, want) in cases {
            let got = keyed(&gpu, "ADBE Color Range", &params, c, false)[3];
            assert!(
                (got - want as f32).abs() < 0.3,
                "{space} {limits:?} {c:?}: {got}, not {want}"
            );
        }
    }
}

#[test]
fn keying_gpu_paths_accept_partial_layer_regions() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(2, 3, 16, 9);
    let input = Pixels::new(rect, |_, _| [0.2, 0.3, 0.1, 1.]);
    let roi = IRect::new(4, 4, 12, 8);
    for name in [
        "ADBE KeyCleaner",
        "ADBE RefineMatte2",
        "ADBE RefineRBMatte",
        "ADBE Unmult",
        "ADBE Extract",
    ] {
        let out = run(&gpu, Rgba16Float, builtin(name), vec![], &input, roi, 1.);
        assert!(out.get(6, 5).iter().all(|n| n.is_finite()), "{name}");
    }
}

/// Screen Balance weighs the greater of the key's two other channels, whichever
/// it is; of two equal ones the first is the screen (AE 26.2.1 at 16 bpc).
#[test]
fn screen_balance_goes_to_the_keys_greater_channel() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(4, 4);
    for (key, balance, c, want) in [
        ([0.3, 0.1, 0.7, 1.], 0., [131., 13., 105.], 101.7),
        ([0.3, 0.1, 0.7, 1.], 100., [131., 13., 105.], 255.),
        ([0.3, 0.1, 0.7, 1.], 0., [163., 65., 196.], 97.5),
        ([0.3, 0.1, 0.7, 1.], 100., [163., 65., 196.], 172.5),
        ([0.3, 0.8, 0.2, 1.], 0., [65., 196., 131.], 146.7),
        ([0.3, 0.8, 0.2, 1.], 100., [65., 196., 131.], 78.6),
        ([0.1, 0.5, 0.5, 1.], 0., [65., 196., 131.], 32.3),
        ([0.1, 0.5, 0.5, 1.], 30., [131., 13., 105.], 255.),
    ] {
        let params = vec![(4, color(key)), (6, Value::Float(balance))];
        let [r, g, b] = c.map(|v: f32| v / 255.);
        let input = Pixels::new(rect, |_, _| [r, g, b, 1.]);
        let fx = builtin("Keylight 906");
        let got = 255. * run(&gpu, Rgba32Float, fx, params, &input, rect, 1.).get(1, 1)[3];
        assert!(
            (got - want).abs() < 0.3,
            "{key:?} {balance} {c:?}: {got}, not {want}"
        );
    }
}

#[test]
fn screen_morphology_fills_neighbourhoods_and_removes_isolated_spots() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(-4, 2, 59, 36);
    let green = [0., 1., 0., 1.];
    let red = [1., 0., 0., 1.];
    let island = Pixels::new(rect, |x, y| if (x, y) == (22, 18) { red } else { green });
    let render = |id, amount, input: &Pixels, roi| {
        run(
            &gpu,
            Rgba16Float,
            builtin("Keylight 906"),
            vec![
                (4, color([0., 1., 0., 1.])),
                (2, Value::Int(5)),
                (id, Value::Float(amount)),
            ],
            input,
            roi,
            1.,
        )
    };
    let tile = IRect::new(15, 11, 31, 26);
    let grown = render(15, 5., &island, tile);
    // AE 26.2.1 (Screen Matte view, 16 bpc): one key pixel grown by 5 is a
    // round, antialiased disc. A pixel at distance d reads clamp(6 - d, 0, 1),
    // 0.343 at (4, 4) and 0 at (6, 0) and at the corners of the 11 x 11 square.
    for y in tile.y0..tile.y1 {
        for x in tile.x0..tile.x1 {
            let d = f64::from((x - 22).pow(2) + (y - 18).pow(2)).sqrt();
            let want = (6. - d).clamp(0., 1.) as f32;
            assert!((grown.get(x, y)[0] - want).abs() < 2e-3, "grow at {x},{y}");
        }
    }
    let removed = render(18, 4., &island, tile);
    assert_eq!(removed.get(22, 18)[0], 0.);
    let hole = Pixels::new(rect, |x, y| if (x, y) == (22, 18) { green } else { red });
    assert_eq!(render(17, 4., &hole, tile).get(22, 18)[0], 1.);
    let softened = render(16, 4., &island, tile);
    assert!(softened.get(22, 18)[0] > softened.get(23, 18)[0]);
    assert!(softened.get(24, 19)[0] > 0.);
    assert_close(
        &render(16, 4., &island, rect),
        &softened,
        tile,
        0.0001,
        "tiled screen softness",
    );
}

/// One pass of the per-pixel disc formula over `rect`: dilation is the max over
/// q of m(q) * clamp(r + 1 - |p - q|, 0, 1), erosion dilates 1 - m, and pixels
/// beyond the layer take no part (AE 26.2.1 does not erode from the layer edge).
fn disc_pass(rect: IRect, m: &[f32], r: f64, dilate: bool) -> Vec<f32> {
    let w = rect.width() as i32;
    let n = (r + 1.).ceil() as i32;
    let mut out = Vec::with_capacity(m.len());
    for y in rect.y0..rect.y1 {
        for x in rect.x0..rect.x1 {
            let mut best = 0f64;
            for dy in -n..=n {
                for dx in -n..=n {
                    let (qx, qy) = (x + dx, y + dy);
                    if !(rect.x0..rect.x1).contains(&qx) || !(rect.y0..rect.y1).contains(&qy) {
                        continue;
                    }
                    let v = f64::from(m[((qy - rect.y0) * w + qx - rect.x0) as usize]);
                    let v = if dilate { v } else { 1. - v };
                    let weight = (r + 1. - f64::from(dx * dx + dy * dy).sqrt()).clamp(0., 1.);
                    best = best.max(v * weight);
                }
            }
            out.push(if dilate { best } else { 1. - best } as f32);
        }
    }
    out
}

/// The screen matte (alpha 1 - green on a pure green key) after Screen
/// Shrink/Grow and the despots against [`disc_pass`]. Radii up to 8 read every
/// pixel in reach and match exactly. Larger ones go through jump flooding per
/// level: exact on a hard-edged matte, at most one level step (1/8) low where
/// grey ramps and plateaus meet (0.066 measured on one pass, 0.10 on two).
#[test]
fn screen_morphology_matches_the_disc_formula() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(-3, 1, 61, 49);
    let soft = |x: i32, y: i32| -> f32 {
        // Hard and soft blobs, a one-pixel line, single pixels and holes.
        let (fx, fy) = (x as f32, y as f32);
        let disc = ((9. - ((fx - 14.).powi(2) + (fy - 16.).powi(2)).sqrt()) / 3.).clamp(0., 1.);
        let square = f32::from((30..42).contains(&x) && (8..20).contains(&y));
        let hole = if (35, 13) == (x, y) { 0. } else { square };
        let line = f32::from(x == 48 && (4..40).contains(&y));
        let dots = match (x, y) {
            (8, 38) => 1.,
            (20, 40) => 0.5,
            (-3, 30) => 1.,
            _ => 0.,
        };
        let edge = f32::from(x >= 26 && y >= 32) * 0.8;
        disc.max(hole).max(line).max(dots).max(edge)
    };
    let hard = |x: i32, y: i32| f32::from(soft(x, y) > 0.5);
    // (parameter, value, passes as (radius, dilate)): Despot Black closes
    // (grow, then shrink by the same radius), Despot White opens.
    let check = |matte: &dyn Fn(i32, i32) -> f32, id: u32, r: f64, tolerance: f32| {
        let passes: &[(f64, bool)] = match id {
            15 if r > 0. => &[(r, true)],
            15 => &[(-r, false)],
            17 => &[(r, true), (r, false)],
            _ => &[(r, false), (r, true)],
        };
        let values: Vec<f32> = (rect.y0..rect.y1)
            .flat_map(|y| (rect.x0..rect.x1).map(move |x| (x, y)))
            .map(|(x, y)| matte(x, y))
            .collect();
        let want = passes
            .iter()
            .fold(values, |m, &(r, dilate)| disc_pass(rect, &m, r, dilate));
        let w = rect.width() as i32;
        let reference = Pixels::new(rect, |x, y| {
            let a = want[((y - rect.y0) * w + x - rect.x0) as usize];
            [a, a, a, 1.]
        });
        let input = Pixels::new(rect, |x, y| [0., 1. - matte(x, y), 0., 1.]);
        let params = vec![
            (4, color([0., 1., 0., 1.])),
            (2, Value::Int(5)),
            (id, Value::Float(r)),
        ];
        let got = run(
            &gpu,
            Rgba32Float,
            builtin("Keylight 906"),
            params,
            &input,
            rect,
            1.,
        );
        assert_close(
            &got,
            &reference,
            rect,
            tolerance,
            &format!("parameter {id} = {r}"),
        );
    };
    for r in [1., 2.5, 3., 4.5, 5., 8.] {
        check(&soft, 15, r, 2e-4);
        check(&soft, 15, -r, 2e-4);
    }
    for (id, r) in [(17, 3.), (17, 8.), (18, 3.), (18, 8.)] {
        check(&soft, id, r, 2e-4);
    }
    for r in [9., 12.5, 30.] {
        for amount in [r, -r] {
            check(&hard, 15, amount, 2e-4);
            check(&soft, 15, amount, 0.07);
        }
    }
    // The second despot pass sees the antialiased rim the first one left, so
    // even a hard matte is grey there: within one level step.
    for (id, r) in [(17, 9.), (17, 12.), (18, 9.), (18, 12.)] {
        check(&hard, id, r, 0.125);
        check(&soft, id, r, 0.125);
    }
}

#[test]
fn colour_guidance_preserves_an_equal_luminance_edge() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(3, 1, 64, 25);
    let input = Pixels::new(rect, |x, _| {
        if x < 30 {
            [0.2, 0., 0., 0.2]
        } else {
            [0., 0.8 * 0.299 / 0.587, 0., 0.8]
        }
    });
    let tile = IRect::new(22, 6, 38, 20);
    let render = |roi| {
        run(
            &gpu,
            Rgba32Float,
            builtin("ADBE KeyCleaner"),
            vec![(1, Value::Float(100.)), (6, Value::Float(6.))],
            &input,
            roi,
            1.,
        )
    };
    let result = render(tile);
    assert!(result.get(29, 10)[3] < 0.22 && result.get(30, 10)[3] > 0.78);
    assert_close(&render(rect), &result, tile, 0.0001, "tiled RGB guidance");
}

#[test]
fn wire_displace_horizontal_clears_a_thick_slanted_wire() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(40, 40);
    // A white wire 10 px thick along the diagonal over blue.
    let input = Pixels::new(rect, |x, y| {
        let d = (x as f32 - y as f32).abs() / std::f32::consts::SQRT_2;
        if d < 5. {
            [1., 1., 1., 1.]
        } else {
            [0., 0., 1., 1.]
        }
    });
    let out = run(
        &gpu,
        Rgba16Float,
        builtin("CC Simple Wire Removal"),
        vec![
            (1, Value::Vec2([4.5, 4.5])),
            (2, Value::Vec2([35.5, 35.5])),
            (3, Value::Int(4)),
            (4, Value::Float(10.)),
            (6, Value::Float(0.)),
        ],
        &input,
        rect,
        1.,
    );
    let [r, g, b, _] = out.get(20, 20);
    assert!(
        r < 0.05 && g < 0.05 && b > 0.95,
        "wire centre: {:?}",
        out.get(20, 20)
    );
}

#[test]
fn universe_unmult_renders_through_unmult() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(0, 0, 3, 1);
    let px = [[0.5, 0.25, 0., 1.], [1., 0.5, 0., 1.], [0.5, 0.75, 1., 1.]];
    let input = Pixels::new(rect, |x, _| px[x as usize]);
    let fx = builtin("Universe_Utilities_Unmult_Premi");
    let render = |values| run(&gpu, Rgba16Float, fx, values, &input, rect, 1.);
    let near = |got: [f32; 4], want: [f32; 4]| {
        assert!(
            got.iter().zip(want).all(|(g, w)| (g - w).abs() < 2e-3),
            "{got:?} != {want:?}"
        );
    };
    // Defaults: black keyed out by the brightest channel.
    let out = render(vec![]);
    near(out.get(0, 0), [0.5, 0.25, 0., 0.5]);
    near(out.get(1, 0), [1., 0.5, 0., 1.]);
    // Unmult off passes the image.
    let out = render(vec![(1, Value::Bool(false)), (3, Value::Float(50.))]);
    near(out.get(0, 0), px[0]);
    // Invert keys out white.
    near(
        render(vec![(2, Value::Bool(true))]).get(2, 0),
        [0., 0.25, 0.5, 0.5],
    );
    // Tolerance drops the dim pixel, the full one stays.
    let out = render(vec![(3, Value::Float(50.))]);
    near(out.get(0, 0), [0.; 4]);
    near(out.get(1, 0), [1., 0.5, 0., 1.]);
}

/// Keylight's gain, clips, replacement, corrections and crops on six colours, as AE
/// 26.2.1's plug-in draws them at 32 bpc: straight colour and alpha.
#[test]
fn keylight_corrects_and_replaces_as_ae_does() {
    let Some(gpu) = context() else { return };
    let colours = [
        [43, 158, 54],
        [200, 150, 120],
        [90, 150, 70],
        [120, 130, 200],
        [30, 60, 40],
        [230, 240, 60],
    ];
    let rect = IRect::from_size(96, 12);
    let input = Pixels::new(rect, |x, _| {
        let c = colours[x as usize / 16].map(|v| v as f32 / 255.);
        [c[0], c[1], c[2], 1.]
    });
    let key = (4, vec![43. / 255., 158. / 255., 54. / 255.]);
    let edge = (73, vec![0.44, 0.72, 0.05]);
    let set = |id: u32, v: f64| (id, vec![v]);
    let cases = [
        (
            vec![key.clone(), set(5, 80.)],
            [
                [0.242, 0.491, 0.265, 0.361],
                [0.509, 0.516, 0.339, 0.591],
                [1., 0.671, 0.162, 0.831],
            ],
        ),
        (
            vec![key.clone(), set(5, 130.)],
            [[0.; 4], [1., 0., 0.12, 0.13], [1., 0.216, 0., 0.599]],
        ),
        (
            vec![key.clone(), set(13, 75.), set(19, 1.)],
            [
                [0.; 4],
                [0.509, 0.399, 0.289, 0.482],
                [0.756, 0.404, 0.052, 1.],
            ],
        ),
        (
            vec![key.clone(), set(13, 75.), set(19, 2.)],
            [
                [0.; 4],
                [0.551, 0.554, 0.342, 0.482],
                [0.902, 0.941, 0.235, 1.],
            ],
        ),
        (
            vec![key.clone(), set(13, 75.)],
            [
                [0.; 4],
                [0.562, 0.452, 0.342, 0.482],
                [0.826, 0.474, 0.122, 1.],
            ],
        ),
        (
            vec![key.clone(), set(12, 57.), set(13, 40.)],
            [
                [0.333, 0.333, 0.333, 1.],
                [0.381, 0.328, 0.275, 1.],
                [0.; 4],
            ],
        ),
        (
            vec![set(36, 1.), set(39, 20.)],
            [
                [0.335, 0.695, 0.369, 1.],
                [0.482, 0.67, 0.42, 1.],
                [0.921, 0.953, 0.388, 1.],
            ],
        ),
        (
            vec![set(36, 1.), set(39, -20.), set(38, 40.)],
            [
                [0., 0.492, 0., 1.],
                [0.137, 0.451, 0.033, 1.],
                [0.869, 0.921, 0., 1.],
            ],
        ),
        (
            vec![set(36, 1.), set(38, -40.), set(37, 60.)],
            [
                [0.341, 0.503, 0.356, 1.],
                [0.424, 0.509, 0.396, 1.],
                [0.691, 0.705, 0.451, 1.],
            ],
        ),
        (
            vec![set(36, 1.), set(41, 3.), set(42, 30.), set(43, 80.)],
            [
                [0.169, 0.283, 0.212, 1.],
                [0.353, 0.356, 0.274, 1.],
                [0.902, 0.536, 0.235, 1.],
            ],
        ),
        (
            vec![set(36, 1.), set(46, 75.), set(47, 10.)],
            [
                [0.231, 0.719, 0.049, 1.],
                [0.415, 0.688, 0.112, 1.],
                [0.964, 1.041, 0.073, 1.],
            ],
        ),
        // Right of the crop the edge colour is keyed like the layer.
        (
            vec![key.clone(), set(76, 50.), edge.clone()],
            [
                [0.; 4],
                [0.678, 0.532, 0.385, 0.361],
                [1., 0.137, 0., 0.253],
            ],
        ),
        // Rolling back what is not clipped is nothing.
        (
            vec![key.clone(), set(76, 50.), edge.clone(), set(14, 2.)],
            [
                [0.; 4],
                [0.678, 0.532, 0.385, 0.361],
                [1., 0.137, 0., 0.253],
            ],
        ),
        // With a softened matte the edge colour's grey is the matte there.
        (
            vec![key, set(76, 50.), edge, set(16, 2.)],
            [
                [0.; 4],
                [0.678, 0.532, 0.385, 0.361],
                [0.743, 0.2, 0.114, 0.403],
            ],
        ),
    ];
    let fx = builtin("Keylight 906");
    for (params, want) in cases {
        let said = format!("{params:?}");
        let params = params.into_iter().map(|(id, v)| {
            let value = match (&v[..], &fx.def().param(id).unwrap().kind) {
                (&[r, g, b], _) => Value::Color([r, g, b, 1.]),
                (&[v], ParamKind::Checkbox) => Value::Bool(v != 0.),
                (&[v], ParamKind::Popup { .. }) => Value::Int(v as i64),
                (v, _) => Value::Float(v[0]),
            };
            (id, value)
        });
        let got = run(&gpu, Rgba32Float, fx, params.collect(), &input, rect, 1.);
        for (colour, want) in [0, 2, 5].into_iter().zip(want) {
            let c = got.get(colour * 16 + 8, 6);
            let premultiplied = [0, 1, 2].map(|k| want[k] * want[3]);
            for k in 0..4 {
                let want = if k == 3 { want[3] } else { premultiplied[k] };
                let off = (c[k] - want).abs();
                assert!(off < 0.004, "{said}, colour {colour}: {c:?}, AE {want:?}");
            }
        }
    }
}
