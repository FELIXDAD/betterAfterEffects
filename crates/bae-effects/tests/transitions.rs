//! The transitions between two clips: both pictures, how far it is, one side alone.

mod common;

use bae_effects::{Standalone, transitions};
use bae_gpu::wgpu;
use bae_model::{EffectRegistry, Value};
use bae_render::effect::{LayerDependency, TransitionAt, TransitionSides};
use bae_render::{EffectLibrary, EffectParams, IRect, ImageAlpha};
use common::*;

const SIZE: IRect = IRect {
    x0: 0,
    y0: 0,
    x1: 48,
    y1: 32,
};
const DISSOLVE: &str = "ADBE Cross Dissolve New";

/// One of the two pictures, and how it is given.
struct Given {
    picture: Pixels,
    alpha: ImageAlpha,
    texel: f64,
}

impl Given {
    fn new(picture: Pixels) -> Self {
        Self {
            picture,
            alpha: ImageAlpha::Premultiplied,
            texel: 1.0,
        }
    }
}

/// `name` at `progress` between two pictures of a sequence of `SIZE`.
fn between(
    name: &str,
    pictures: [Option<&Given>; 2],
    progress: f64,
    format: wgpu::TextureFormat,
) -> Option<Pixels> {
    between_with(name, Vec::new(), pictures, (progress, 0.04), format, SIZE)
}

fn between_with(
    name: &str,
    params: Vec<(u32, Value)>,
    [goes, comes]: [Option<&Given>; 2],
    (progress, step): (f64, f64),
    format: wgpu::TextureFormat,
    frame: IRect,
) -> Option<Pixels> {
    let gpu = context()?;
    let fx = transitions::get(name).unwrap();
    let inst = instance(name, params);
    let p = EffectParams {
        float: format == F32,
        layer_bounds: frame,
        transition: Some(TransitionAt {
            progress,
            step,
            sides: match (goes, comes) {
                (Some(_), None) => TransitionSides::Goes,
                (None, Some(_)) => TransitionSides::Comes,
                _ => TransitionSides::Both,
            },
        }),
        ..EffectParams::new(&inst)
    };
    let mut target = Standalone::new(gpu.clone(), format);
    let nothing = Given::new(Pixels::new(frame, |_, _| [0.0; 4]));
    let given = |g: &Given| {
        let mut image = g.picture.upload(&gpu, format);
        image.alpha = g.alpha;
        image.pixel_scale = g.texel;
        let r = image.rect;
        image.rect = IRect::new(
            r.x0,
            r.y0,
            r.x0 + (f64::from(r.width()) * g.texel) as i32,
            r.y0 + (f64::from(r.height()) * g.texel) as i32,
        );
        image
    };
    let input = given(goes.unwrap_or(&nothing));
    if let Some(comes) = comes {
        target.set_effect_inputs(vec![(LayerDependency::comes(), given(comes))], Vec::new());
    }
    let out = fx.render(&mut target, &p, &input, frame).unwrap();
    target.finish().unwrap();
    Some(Pixels::download(&gpu, &out))
}

fn pictures() -> [Given; 2] {
    let other = |x: i32, y: i32| {
        let a = if x < 24 { 1.0 } else { 0.25 };
        [0.9 * a, y as f32 / 32.0 * a, x as f32 / 48.0 * a, a]
    };
    [test_image(SIZE), Pixels::new(SIZE, other)].map(Given::new)
}

/// Part `t` of the one and the rest of the other, premultiplied.
fn mixed(a: &Pixels, b: &Pixels, t: f32) -> Pixels {
    Pixels::new(SIZE, |x, y| {
        let (a, b) = (a.get(x, y), b.get(x, y));
        std::array::from_fn(|k| a[k] * (1.0 - t) + b[k] * t)
    })
}

#[test]
fn a_dissolve_is_evenly_one_and_the_other() {
    let [a, b] = pictures();
    for t in [0.0, 0.04, 0.48, 0.96, 1.0] {
        let Some(got) = between(DISSOLVE, [Some(&a), Some(&b)], t, F32) else {
            return;
        };
        let want = mixed(&a.picture, &b.picture, t as f32);
        assert_close(&got, &want, SIZE, 1e-6, &format!("at {t}"));
    }
}

/// Premiere 26.0.2's own frames 6, 12 and 18 of 25: grey `GOES` to grey `COMES`, the numbers of
/// its pictures.
const GOES: [u8; 4] = [51, 205, 128, 205];
const COMES: [u8; 4] = [65, 65, 194, 215];
#[rustfmt::skip]
const PREMIERE: [(&str, [[u8; 4]; 3]); 11] = [
    ("AE_Impact_Dissolve", [[53, 183, 138, 206], [58, 139, 159, 210], [62, 92, 181, 213]]),
    ("ADBE Cross Dissolve New", [[54, 171, 144, 207], [58, 137, 160, 210], [61, 104, 175, 212]]),
    ("ADBE Cross Dissolve", [[54, 171, 144, 207], [58, 137, 160, 210], [61, 104, 175, 212]]),
    ("Impact_Film_Dissolve", [[54, 192, 141, 206], [58, 161, 164, 210], [62, 115, 183, 213]]),
    ("ADBE Film Dissolve", [[55, 184, 148, 207], [58, 160, 164, 210], [61, 128, 179, 212]]),
    ("Impact_Additive_Dissolve", [[67, 220, 177, 255], [92, 220, 255, 255], [81, 133, 235, 255]]),
    ("ADBE Additive Dissolve", [[82, 236, 221, 255], [113, 255, 255, 255], [93, 179, 255, 255]]),
    ("AE_Impact_Dip_To_Black", [[39, 157, 99, 157], [5, 19, 15, 21], [44, 44, 133, 148]]),
    ("ADBE Dip To Black", [[27, 106, 67, 106], [2, 8, 5, 8], [28, 28, 85, 95]]),
    ("AE_Impact_Dip_To_White", [[188, 230, 202, 230], [255; 4], [207, 207, 233, 240]]),
    ("ADBE Dip To White", [[149, 229, 189, 229], [247, 253, 250, 253], [171, 171, 228, 237]]),
];

#[test]
fn they_are_premieres_to_a_level() {
    let grey = |of: [u8; 4]| {
        Given::new(Pixels::new(SIZE, |x, _| {
            let v = f32::from(of[(x / 12) as usize]) / 255.0;
            [v, v, v, 1.0]
        }))
    };
    let (a, b) = (grey(GOES), grey(COMES));
    for (name, frames) in PREMIERE {
        for (i, want) in frames.into_iter().enumerate() {
            let k = 6 * (i + 1);
            let Some(got) = between(name, [Some(&a), Some(&b)], k as f64 / 25.0, F16) else {
                return;
            };
            for (at, want) in want.into_iter().enumerate() {
                let [v, _, _, alpha] = unpremultiply(got.get(12 * at as i32 + 6, 16));
                let off = v * 255.0 - f32::from(want);
                assert!(off.abs() < 1.5, "{name}, {k}: {off} from {want}");
                // (The new Additive Dissolve is not whole in between.)
                let whole = match name {
                    "Impact_Additive_Dissolve" => [252, 239, 249][i],
                    _ => 255,
                };
                let off = alpha * 255.0 - whole as f32;
                assert!(off.abs() < 1.0, "{name}, {k}: alpha {off} from {whole}");
            }
        }
    }
}

const MOVES: &str = include_str!("transitions/moves.txt");
const NEWER: &str = include_str!("transitions/newer.txt");
const HALVES: &str = include_str!("transitions/halves.txt");
const RARE: &str = include_str!("transitions/rare.txt");
const PLACES: [(i32, i32); 8] = [
    (40, 20),
    (150, 20),
    (280, 30),
    (90, 88),
    (230, 95),
    (30, 150),
    (170, 140),
    (300, 165),
];
/// The size those pictures have.
const LARGE: IRect = IRect {
    x0: 0,
    y0: 0,
    x1: 320,
    y1: 180,
};

/// Red and green say where a pixel is, blue of which picture.
fn places(blue: f32) -> Given {
    let level = |v: f32| (v * 255.0).round() / 255.0;
    Given::new(Pixels::new(LARGE, |x, y| {
        let at = |i: i32, n: f32| level(0.2 + 0.6 * i as f32 / n);
        [at(x, 319.0), at(y, 179.0), blue, 1.0]
    }))
}

/// What a line of `moves.txt` or `newer.txt` says: the transition, its settings, the colours.
fn compared(file: &str, [a, b]: [Given; 2], where_: [(i32, i32); 8], off_by: (i32, i32)) {
    compared_at([6.0, 12.0, 18.0], file, [a, b], where_, off_by);
}

fn compared_at(
    frames: [f64; 3],
    file: &str,
    [a, b]: [Given; 2],
    where_: [(i32, i32); 8],
    (off_by, edges): (i32, i32),
) {
    let mut wrong = Vec::new();
    for line in file.lines().filter(|l| !l.starts_with('#')) {
        let of: Vec<_> = line.split('|').collect();
        let (name, settings) = (of[0], of[1]);
        let number = |text: &str| text.parse::<f64>().unwrap();
        let params: Vec<_> = (settings.split(',').filter(|s| !s.is_empty()))
            .map(|s| {
                let (id, value) = s.split_once('=').unwrap();
                let value = match value.split_at(1) {
                    ("i", i) => Value::Int(i.parse().unwrap()),
                    ("b", _) => Value::Bool(true),
                    ("c", at) => {
                        let (x, y) = at.split_once(':').unwrap();
                        Value::Vec2([number(x), number(y)])
                    }
                    _ => Value::Float(number(value)),
                };
                (id.parse().unwrap(), value)
            })
            .collect();
        for (k, want) in frames.into_iter().zip(&of[2..]) {
            let at = (k / 25.0, 0.04);
            let two = [Some(&a), Some(&b)];
            let Some(got) = between_with(name, params.clone(), two, at, F16, LARGE) else {
                return;
            };
            for (i, (x, y)) in where_.into_iter().enumerate() {
                let want: [i32; 3] = std::array::from_fn(|c| {
                    i32::from_str_radix(&want[6 * i + 2 * c..][..2], 16).unwrap()
                });
                // (What is wanted is to be between what is there and next to it.)
                let around = (-edges..=edges)
                    .flat_map(|dy| (-edges..=edges).map(move |dx| (x + dx, y + dy)))
                    .map(|(x, y)| got.get(x, y).map(|v| (v * 255.0).round() as i32));
                let around: Vec<_> = around.collect();
                let far = |c: usize| {
                    let all = around.iter().map(|v| v[c]);
                    let (low, high) = (all.clone().min().unwrap(), all.max().unwrap());
                    want[c] < low - off_by || want[c] > high + off_by
                };
                let got = around[around.len() / 2];
                if (0..3).any(far) {
                    let place = format!("{name} {settings}, frame {k}, {x} {y}");
                    wrong.push(format!("{place}: {got:?}, not {want:?}"));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} places:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn pictures_move_as_in_premiere() {
    compared(MOVES, [places(0.2), places(0.8)], PLACES, (2, 0));
}

/// Those it only keeps for older projects; an edge may be a pixel off.
#[test]
fn rare_ones_are_premieres_too() {
    let two = [places(0.2), places(0.8)];
    compared_at([5.0, 12.0, 18.0], RARE, two, PLACES, (4, 1));
}

/// Which blocks come first is by chance in Premiere too: here it is as many as there.
#[test]
fn chance_gives_as_much_as_in_premiere() {
    let shares = [
        ("ADBE Random Blocks", [0.2, 0.48, 0.72]),
        ("ADBE Random Wipe", [0.16, 0.473, 0.743]),
    ];
    let (a, b) = (places(0.2), places(0.8));
    for (name, want) in shares {
        for (k, want) in [5.0, 12.0, 18.0].into_iter().zip(want) {
            let at = (k / 25.0, 0.04);
            let two = [Some(&a), Some(&b)];
            let Some(got) = between_with(name, Vec::new(), two, at, F16, LARGE) else {
                return;
            };
            let there = (0..180 * 320).filter(|i| got.get(i % 320, i / 320)[2] > 0.5);
            let share = there.count() as f64 / (180.0 * 320.0);
            assert!(
                (share - want).abs() < 0.06,
                "{name}, {k}: {share}, not {want}"
            );
        }
    }
}

/// Half way all of the picture that goes is its negative.
#[test]
fn a_random_invert_is_all_negative_in_the_middle() {
    let (a, b) = (places(0.2), places(0.8));
    let two = [Some(&a), Some(&b)];
    let at = (0.48, 0.04);
    let Some(got) = between_with("ADBE Random Invert", Vec::new(), two, at, F16, LARGE) else {
        return;
    };
    for (x, y) in PLACES {
        let (got, of) = (got.get(x, y), a.picture.get(x, y));
        for c in 0..3 {
            assert!((got[c] + of[c] - 1.0).abs() < 0.01, "{x} {y}: {got:?}");
        }
    }
}

/// Its newer ones have soft edges: some of the places are on one, less than a pixel from where
/// Premiere has it.
#[test]
fn newer_ones_are_premieres_too() {
    compared(NEWER, [places(0.2), places(0.8)], PLACES, (6, 1));
}

/// Two pictures of two colours each: what is blurred, what is lighter, and the colour one dips
/// to by itself (near it: how Premiere takes that from a picture is not known).
#[test]
fn pictures_with_edges_in_premiere() {
    let level = |v: f32| (v * 255.0).round() / 255.0;
    let of = |first: fn(i32, i32) -> bool, a: [f32; 3], b: [f32; 3]| {
        Given::new(Pixels::new(LARGE, |x, y| {
            let picked = if first(x, y) { a } else { b };
            let [r, g, b] = picked.map(level);
            [r, g, b, 1.0]
        }))
    };
    let a = of(|x, _| x < 80, [0.9, 0.1, 0.2], [0.2, 0.5, 0.3]);
    let b = of(|_, y| y < 45, [0.1, 0.8, 0.3], [0.6, 0.2, 0.7]);
    let near = [
        (20, 20),
        (20, 100),
        (78, 100),
        (82, 100),
        (200, 20),
        (200, 43),
        (200, 47),
        (300, 150),
    ];
    compared(HALVES, [a, b], near, (8, 0));
}

#[test]
fn every_transition_is_compared() {
    let of = |file: &'static str| file.lines().filter_map(|l| l.split('|').next());
    let mut seen: Vec<_> = of(MOVES)
        .chain(of(NEWER))
        .chain(of(HALVES))
        .chain(of(RARE))
        .collect();
    // (Those that go by chance.)
    seen.extend([
        "ADBE Random Blocks",
        "ADBE Random Wipe",
        "ADBE Random Invert",
    ]);
    seen.extend(PREMIERE.iter().map(|(name, _)| *name));
    for t in transitions::all() {
        let name = t.info.match_name.as_str();
        assert!(seen.contains(&name), "{name} is not compared with Premiere");
    }
}

/// Backwards the two change places and time runs the other way: Premiere's Wipe reversed has
/// its edge as far from the other side.
#[test]
fn a_wipe_counts_its_frames_backwards_too() {
    let (a, b) = (places(0.2), places(0.8));
    let edge = |at, two| {
        let got = between_with("ADBE Wipe", Vec::new(), two, at, F16, LARGE)?;
        let blue: f32 = (0..320).map(|x| got.get(x, 90)[2]).sum();
        // How much of the row is of the picture with more of it.
        Some((blue - 0.2 * 320.0) / 0.6)
    };
    let want = 320.0 * 7.0 / 26.0;
    let Some(there) = edge((6.0 / 25.0, 0.04), [Some(&a), Some(&b)]) else {
        return;
    };
    assert!((there - want).abs() < 0.2, "{there}");
    let back = edge((19.0 / 25.0, -0.04), [Some(&b), Some(&a)]).unwrap();
    assert!((back - want).abs() < 0.2, "{back}");
}

/// One picture alone, (128, 129, 51) and whole: what Premiere has of it at frames 6, 12, 18 and
/// 24 where it comes, and where it goes. (A colour that is not there at all is black here.)
#[rustfmt::skip]
const ALONE: [(&str, [[[u8; 4]; 4]; 2]); 7] = [
    ("ADBE Cross Dissolve", [
        [[128, 129, 51, 61], [128, 129, 51, 122], [128, 129, 51, 184], [128, 129, 51, 245]],
        [[128, 129, 51, 194], [128, 129, 51, 133], [128, 129, 51, 71], [128, 129, 51, 10]],
    ]),
    ("ADBE Film Dissolve", [
        [[128, 129, 51, 61], [128, 129, 51, 122], [128, 129, 51, 184], [128, 129, 51, 245]],
        [[128, 129, 51, 194], [128, 129, 51, 133], [128, 129, 51, 71], [128, 129, 51, 10]],
    ]),
    ("ADBE Additive Dissolve", [
        [[0, 0, 0, 0], [0, 0, 0, 0], [128, 129, 51, 112], [128, 129, 51, 235]],
        [[128, 129, 51, 133], [128, 129, 51, 10], [0, 0, 0, 0], [0, 0, 0, 0]],
    ]),
    ("Impact_Additive_Dissolve", [
        [[128, 129, 51, 64], [128, 129, 51, 183], [128, 129, 51, 247], [128, 129, 51, 255]],
        [[128, 129, 51, 250], [128, 129, 51, 199], [128, 129, 51, 84], [128, 129, 51, 1]],
    ]),
    ("ADBE Dip To White", [
        [[255, 255, 255, 122], [255, 255, 255, 245], [199, 199, 165, 255], [139, 139, 67, 255]],
        [[189, 189, 149, 255], [250, 250, 247, 255], [255, 255, 255, 143], [255, 255, 255, 20]],
    ]),
    ("AE_Impact_Dip_To_Black", [
        [[56, 56, 22, 255], [94, 94, 37, 255], [118, 118, 47, 255], [128, 128, 51, 255]],
        [[121, 121, 48, 255], [99, 99, 39, 255], [63, 63, 25, 255], [13, 13, 5, 90]],
    ]),
    ("AE_Impact_Dip_To_White", [
        [[243, 243, 240, 255], [209, 209, 197, 255], [162, 163, 130, 255], [129, 129, 55, 255]],
        [[155, 155, 117, 255], [202, 202, 188, 255], [239, 239, 235, 255], [255, 255, 255, 90]],
    ]),
];

#[test]
fn one_picture_alone_is_premieres_too() {
    let one = Given::new(Pixels::new(SIZE, |_, _| {
        [128.0 / 255.0, 129.0 / 255.0, 51.0 / 255.0, 1.0]
    }));
    for (name, sides) in ALONE {
        for (comes, frames) in [true, false].into_iter().zip(sides) {
            for (i, want) in frames.into_iter().enumerate() {
                let k = 6 * (i + 1);
                let two = if comes {
                    [None, Some(&one)]
                } else {
                    [Some(&one), None]
                };
                let Some(got) = between(name, two, k as f64 / 25.0, F16) else {
                    return;
                };
                let got = got.get(20, 10);
                let alpha = f32::from(want[3]) / 255.0;
                for (c, want) in want.into_iter().enumerate() {
                    // (Seen with its alpha: where there is next to nothing its colour is not
                    // known.)
                    let part = if c == 3 { 1.0 } else { alpha };
                    let off = got[c] * 255.0 - f32::from(want) * part;
                    assert!(
                        off.abs() < 1.3,
                        "{name}, comes {comes}, {k}: {got:?}, {want}"
                    );
                }
            }
        }
    }
}

/// Pictures smaller than the frame: Premiere's older dip turns all of it white, the newer only
/// where they are.
#[test]
fn a_dip_of_two_smaller_pictures() {
    let part = IRect::new(8, 4, 40, 20);
    let small = Given::new(Pixels::new(part, |_, _| [0.4, 0.4, 0.4, 1.0]));
    for (name, around) in [("ADBE Dip To White", 0.96), ("AE_Impact_Dip_To_White", 0.0)] {
        let two = [Some(&small), Some(&small)];
        let Some(got) = between(name, two, 0.48, F32) else {
            return;
        };
        let [v, _, _, alpha] = got.get(2, 2);
        let off = (v - around).abs().max((alpha - around).abs());
        assert!(off < 1e-5, "{name}: {v}, {alpha}");
        let [v, _, _, alpha] = got.get(20, 10);
        assert!(
            v > 0.95 && (alpha - 1.0).abs() < 1e-5,
            "{name}: {v}, {alpha}"
        );
    }
}

/// With one side there is only a clip that comes or goes: over what is below, transparent.
#[test]
fn a_side_that_is_not_there_is_transparent() {
    let [a, b] = pictures();
    let clear = Pixels::new(SIZE, |_, _| [0.0; 4]);
    let Some(got) = between(DISSOLVE, [Some(&a), None], 0.25, F32) else {
        return;
    };
    let want = mixed(&a.picture, &clear, 0.25);
    assert_close(&got, &want, SIZE, 1e-6, "a clip that goes");
    let got = between(DISSOLVE, [None, Some(&b)], 0.25, F32).unwrap();
    let want = mixed(&clear, &b.picture, 0.25);
    assert_close(&got, &want, SIZE, 1e-6, "a clip that comes");
}

/// The two come as they are: a part of the frame, straight or opaque, smaller.
#[test]
fn the_two_need_not_be_alike() {
    let [a, b] = pictures();
    let part = IRect::new(8, 4, 40, 20);
    let small = Given::new(Pixels::new(part, |x, y| b.picture.get(x, y)));
    let Some(got) = between(DISSOLVE, [Some(&a), Some(&small)], 0.5, F32) else {
        return;
    };
    let want = mixed(&a.picture, &small.picture, 0.5);
    assert_close(&got, &want, SIZE, 1e-6, "a part of the frame");

    let straight = Given {
        picture: b.picture.map(unpremultiply),
        alpha: ImageAlpha::Straight,
        texel: 1.0,
    };
    let got = between(DISSOLVE, [Some(&a), Some(&straight)], 0.5, F32).unwrap();
    let want = mixed(&a.picture, &b.picture, 0.5);
    assert_close(&got, &want, SIZE, 1e-6, "straight");

    let halves = IRect::from_size(24, 16);
    let half = Given {
        picture: Pixels::new(halves, |_, _| [0.2, 0.4, 0.6, 1.0]),
        alpha: ImageAlpha::Opaque,
        texel: 2.0,
    };
    let got = between(DISSOLVE, [Some(&half), Some(&b)], 0.5, F32).unwrap();
    let even = Pixels::new(SIZE, |_, _| [0.2, 0.4, 0.6, 1.0]);
    let inner = SIZE.inflate(-2);
    assert_close(
        &got,
        &mixed(&even, &b.picture, 0.5),
        inner,
        1e-6,
        "of half size",
    );
}

/// In a list of their own: neither the effects nor what draws them has one by the name.
#[test]
fn a_transition_is_no_effect() {
    let mut defs = EffectRegistry::new();
    let mut library = EffectLibrary::new();
    bae_effects::register(&mut defs, &mut library);
    for t in transitions::all() {
        let name = t.info.match_name.as_str();
        assert!(t.effect().is_transition(), "{name}");
        assert!(!t.info.name_zh.is_empty(), "{name}");
        assert_ne!(bae_effects::category_zh(&t.info.category), "其他");
        library.register(t.effect());
        assert!(library.transition(name).is_some());
    }
    assert!(library.get(DISSOLVE).is_none());
    assert_eq!(library.len(), bae_effects::builtins().len());
    assert!(
        bae_effects::builtins()
            .iter()
            .all(|b| !b.effect().is_transition())
    );
}

/// What a project says and what the options here are in the order of.
#[test]
fn a_direction_is_an_option() {
    let of = transitions::direction;
    assert_eq!(of("ADBE Wipe", 8), Some(4));
    assert_eq!(of("ADBE Wipe", 128), Some(8));
    assert_eq!(of("ADBE Push", 2), Some(2));
    assert_eq!(of("ADBE Push", 16), None);
    assert_eq!(of("ADBE Inset", 128), Some(1));
    assert_eq!(of("ADBE Inset", 32), Some(3));
    assert_eq!(of("ADBE Band Wipe", 10), Some(1));
    assert_eq!(of("ADBE Band Wipe", 5), Some(2));
    assert_eq!(of("ADBE Iris Round", 8), None);
    assert_eq!(of("ADBE Wipe", 0), None);
}

/// Parameters every newer transition has that say nothing about the picture, and those that only
/// matter once another one, which is said to be missing, is set.
const QUIET: [&str; 34] = [
    "Error occurred",
    "Transition Timing",
    "Start",
    "End",
    "Controls",
    "",
    "Seed",
    "Visual Curve Editor",
    "Curve Graph",
    "Applied Version",
    "Source B Layer",
    "Overlays Enabled",
    "Sequence Width",
    "Sequence Height",
    "Sequence Pixel Ratio",
    // Of the focus, the blur, the second tone.
    "Focus Position",
    "Invert Focus",
    "Blur Duration",
    "Ambient",
    // Of another way to ease.
    "Bounces",
    "Initial Velocity",
    "Elasticity",
    "Frequency",
    "Amplitude",
    "Decay",
    "Prevent Undershoot",
    "Ease",
    "Stop",
    "Drive",
    "Skew Curve",
    // Of the stroke, of the spin.
    "Stroke",
    "Width",
    "Edge Behavior",
    "FI Motion Blur Engine",
];
const STROKE: [&str; 7] = [
    "Grow",
    "Color",
    "Glow Range",
    "Shadow Range",
    "Uniform Shadow",
    "Enable Motion Blur",
    "Motion Blur",
];

/// What reads a project of Premiere's knows these transitions as they are here, and nothing one
/// of them is saved with is left unsaid.
#[test]
fn a_project_is_read_as_they_are() {
    use bae_interop_edit::transitions::{KNOWN, known};
    assert_eq!(KNOWN.len(), transitions::all().len());
    for t in transitions::all() {
        let name = t.info.match_name.as_str();
        let known = known(name).unwrap_or_else(|| panic!("{name} is not known"));
        let mut own: Vec<_> = t.def().params.iter().map(|p| p.id).collect();
        let mut said = known.params.to_vec();
        own.sort_unstable();
        said.sort_unstable();
        assert_eq!(own, said, "{name}");
        for (i, side) in known.sides.iter().enumerate() {
            assert_eq!(
                transitions::direction(name, *side),
                Some(i as i64 + 1),
                "{name}"
            );
        }
        let any = (0..8).any(|bit| transitions::direction(name, 1 << bit).is_some());
        assert_eq!(any, !known.sides.is_empty(), "{name}");
    }
    let saved = include_str!("../../../docs/reference/pr/effects.json");
    let saved: serde_json::Value = serde_json::from_str(saved).unwrap();
    let mut newer = 0;
    for t in saved["transitions"].as_array().unwrap() {
        let name = t[0].as_str().unwrap();
        let Some(known) = known(name) else {
            continue;
        };
        // (A new one comes from where it does here.)
        if let Some(from) = t[2].as_str() {
            let from: u32 = from.parse().unwrap();
            assert!(
                known.usual == from || known.sides.contains(&from),
                "{name}: {from}"
            );
        }
        if !name.contains("Impact_") {
            continue;
        }
        newer += 1;
        for p in t[3].as_array().unwrap() {
            let (id, called) = (p[0].as_u64().unwrap() as u32, p[1].as_str().unwrap());
            let missing = known.missing.iter().find(|(m, _)| *m == id);
            if let Some((_, usual)) = missing {
                let start = match p[2].as_str().unwrap() {
                    "false" => 0.0,
                    number => number.parse().unwrap(),
                };
                assert_eq!(*usual, start, "{name}: {called}");
            }
            let said = known.params.contains(&id) || missing.is_some();
            let quiet = QUIET.contains(&called) || STROKE.contains(&called);
            assert!(
                said || quiet,
                "{name}: nothing says what {id} {called} does"
            );
        }
    }
    assert_eq!(newer, 12);
}

/// At 8K, as blurred and as fast as they go, a push and a roll are drawn all the same: what is
/// blurred is no longer than the graphics card has pictures.
#[test]
fn the_fastest_at_8k_are_drawn() {
    let Some(gpu) = context() else { return };
    let frame = IRect::from_size(7680, 4320);
    let small = IRect::from_size(320, 180);
    let [a, b] = [0.3, 0.8].map(|blue| {
        // (Pictures of a corner: what is beyond is transparent.)
        Pixels::new(small, |x, y| {
            [x as f32 / 320.0, y as f32 / 180.0, blue, 1.0]
        })
        .upload(&gpu, F16)
    });
    let all = |id| (id, Value::Float(100.0));
    let cases = [
        ("AE_Impact_Push", vec![all(6), all(29), all(30)]),
        ("AE_Impact_Roll", vec![all(6), all(30), all(31)]),
    ];
    for (name, params) in cases {
        for to in [1.0, 3.0] {
            let mut params = params.clone();
            params.push((5, Value::Float(to)));
            let inst = instance(name, params);
            let mut target = Standalone::new(gpu.clone(), F16);
            target.set_effect_inputs(vec![(LayerDependency::comes(), b.clone())], Vec::new());
            let p = EffectParams {
                layer_bounds: frame,
                transition: Some(TransitionAt {
                    progress: 0.5,
                    step: 0.04,
                    sides: TransitionSides::Both,
                }),
                ..EffectParams::new(&inst)
            };
            let fx = transitions::get(name).unwrap();
            let out = fx.render(&mut target, &p, &a, frame).unwrap();
            target.finish().unwrap();
            assert_eq!(out.rect, frame, "{name}");
        }
    }
    assert!(!gpu.is_lost());
}
