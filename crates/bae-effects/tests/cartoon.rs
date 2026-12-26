//! Cartoon against After Effects 26.2.1, number by number: `tests/ae/cartoon.txt` has what
//! `tests/ae/cartoon.jsx` read there, lines of a picture under sixteen settings.
mod common;
use bae_model::Value;
use bae_render::IRect;
use common::*;

const SIZE: [u32; 2] = [96, 64];

/// The picture of `cartoon.jsx`: four colours, some fine steps between two that are alike,
/// and nothing at the right.
fn picture() -> Pixels {
    let colors = [
        [0.7, 0.3, 0.1],
        [0.1, 0.5, 0.9],
        [0.8, 0.8, 0.15],
        [0.15, 0.1, 0.9],
    ];
    Pixels::new(IRect::from_size(SIZE[0], SIZE[1]), |x, y| {
        let [r, g, b] = if (24..48).contains(&x) && (24..36).contains(&y) {
            let i = (x - 24) as f32;
            [0.4 + i * 0.004, 0.4 - i * 0.002, 0.5]
        } else if x < 72 {
            colors[((x / 24 + y / 16) % 4) as usize]
        } else if x < 84 && (8..56).contains(&y) {
            [0.75, 0.75, 0.2]
        } else {
            return [0.0; 4];
        };
        [r, g, b, 1.0]
    })
}

fn settings(words: &str) -> Vec<(u32, Value)> {
    let words = words.split(' ').filter(|w| *w != "default");
    let one = |word: &str| {
        let (id, value) = word.split_once('=').unwrap();
        let value: f64 = value.parse().unwrap();
        match id.parse().unwrap() {
            1 => (1, Value::Int(value as i64)),
            id => (id, Value::Float(value)),
        }
    };
    words.map(one).collect()
}

#[test]
fn cartoon_is_after_effects_number_by_number() {
    let Some(gpu) = context() else { return };
    let input = picture();
    let mut drawn: Option<(&str, Pixels)> = None;
    let (mut wrong, mut worst) = (Vec::new(), 0.0_f32);
    for line in include_str!("ae/cartoon.txt").lines() {
        let (head, numbers) = line.split_once(" | ").unwrap();
        let (words, at) = head.split_once(" @").unwrap();
        if drawn.as_ref().is_none_or(|(of, _)| *of != words) {
            let effect = builtin("ADBE Cartoonify");
            let output = run(&gpu, F32, effect, settings(words), &input, input.rect, 1.0);
            drawn = Some((words, output));
        }
        let output = &drawn.as_ref().unwrap().1;
        let at: Vec<i32> = at.split(' ').map(|v| v.parse().unwrap()).collect();
        let mut most = (0.0_f32, String::new());
        for (i, pixel) in numbers.split(' ').enumerate() {
            let ae: Vec<f32> = pixel.split(',').map(|v| v.parse().unwrap()).collect();
            let i = i as i32;
            let (x, y) = match at[2] {
                1 => (at[0], at[1] + i),
                _ => (at[0] + i, at[1]),
            };
            let got = output.get(x, y);
            // (Colours as they are, not times the alpha.)
            let want = [ae[0] * ae[2], ae[1] * ae[2], ae[2]];
            let off = [got[0] - want[0], got[1] - want[1], got[3] - want[2]];
            let off = off.map(f32::abs).into_iter().fold(0.0, f32::max);
            if off > most.0 {
                most = (off, format!("{x},{y}: {got:?}, AE {ae:?}"));
            }
        }
        worst = worst.max(most.0);
        if most.0 > 0.002 {
            wrong.push(format!("{words} @{at:?} {}: {}", most.0, most.1));
        }
    }
    eprintln!("at most {worst} apart");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A part of the picture is that part of the whole.
#[test]
fn cartoon_reads_as_far_as_it_says() {
    let Some(gpu) = context() else { return };
    let input = picture();
    let effect = builtin("ADBE Cartoonify");
    for (words, part) in [
        ("default", IRect::new(30, 20, 41, 33)),
        ("1=2 10=4 15=20", IRect::new(50, 40, 61, 48)),
        ("1=1 2=12 3=60", IRect::new(20, 10, 29, 30)),
    ] {
        let all = run(&gpu, F32, effect, settings(words), &input, input.rect, 1.0);
        let one = instance("ADBE Cartoonify", settings(words));
        let params = bae_render::EffectParams {
            layer_bounds: input.rect,
            ..bae_render::EffectParams::new(&one)
        };
        let reads = effect.effect().input_roi(&params, part);
        let near = reads.intersect(&input.rect);
        let cut = Pixels::new(near, |x, y| input.get(x, y));
        let own = run(&gpu, F32, effect, settings(words), &cut, part, 1.0);
        assert_close(&own, &all, part, 0.0005, words);
    }
}
