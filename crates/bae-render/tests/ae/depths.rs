//! Blending modes in projects of 16 and 32 bits per channel, colours above 1 and
//! below 0 included: what After Effects 26.2.1 makes of pairs of colours
//! (`blend_depths.txt`, written by `blend_depths.jsx` in AE from the images
//! `ae_compare prepare` writes).

#![allow(dead_code)]

use std::path::Path;

use bae_media::export::{EncodeSettings, ExrCompression, VideoCodec, write_image_file};
use bae_media::{AlphaMode, ColorInfo, CpuFrame, PixelAspect, PixelFormat};
use bae_model::FrameRate;

/// Straight colour and alpha, below and on top.
type Pair = ([f32; 4], [f32; 4]);

/// The three sets of pairs: colours at five pairs of opacities, greys, and colours for
/// the modes that take a pixel's channels together.
pub fn pairs() -> [(&'static str, Vec<Pair>); 3] {
    let byte = |c: [f32; 3]| c.map(|v| v / 255.0);
    let mut colors = [
        ([213., 98., 27.], [73., 205., 144.]),
        ([255., 0., 0.], [0., 255., 0.]),
        ([44., 88., 132.], [185., 106., 27.]),
        ([150., 95., 40.], [65., 120., 175.]),
        ([102., 102., 102.], [19., 210., 0.]),
        ([237., 51., 102.], [90., 48., 190.]),
    ]
    .map(|(b, s)| (byte(b), byte(s)))
    .to_vec();
    colors.extend([
        ([0.2, 0.5, 0.8], [0.5, 0.5, 0.5]),
        ([0., 0.5, 1.], [1., 0.5, 0.]),
        ([0.4, 0.6, 0.2], [2.5, 0.3, 0.7]),
        ([3., 0.6, 0.2], [0.4, 0.3, 0.7]),
        ([4., 2., 0.5], [1.5, 0.8, 3.]),
        ([0.4, 0.6, 0.2], [-0.3, 0.5, 0.9]),
        ([-0.2, 0.6, 0.3], [0.4, 0.3, 0.7]),
        ([8., 8., 8.], [2., 2., 2.]),
    ]);
    let with = |[r, g, b]: [f32; 3], a: f32| [r, g, b, a];
    let opacities = [(1., 1.), (1., 0.5), (0.5, 1.), (0.5, 0.5), (0.75, 0.25)];
    let a = colors
        .iter()
        .flat_map(|(b, s)| opacities.map(|(ab, a)| (with(*b, ab), with(*s, a))));
    let levels = [-0.2, 0., 0.1, 0.3, 0.5, 0.7, 1., 1.5, 4.];
    let b = levels
        .iter()
        .flat_map(|b| levels.map(|s| ([*b, *b, *b, 1.], [s, s, s, 1.])));
    let mut state = 7_u32;
    let mut next = |lo: f32, hi: f32| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        // (Three decimals: the file has the same numbers.)
        ((lo + (hi - lo) * (state >> 8) as f32 / 16_777_216.) * 1000.).round() / 1000.
    };
    let mut c = Vec::new();
    for i in 0..72 {
        let (lo, hi) = if i < 24 { (0., 1.) } else { (-0.3, 2.5) };
        let mut color = |a: f32| [next(lo, hi), next(lo, hi), next(lo, hi), a];
        let of = |i: usize| [1., 0.5, 0.8][i % 3];
        c.push((color(of(i)), color(of(i / 3))));
    }
    [("a", a.collect()), ("b", b.collect()), ("c", c)]
}

/// The pairs as `<set>_dst.exr` and `<set>_src.exr`, 4 x 4 pixels each in rows of 9,
/// in linear light: AE's working gamma of 2.4 makes them the numbers.
pub fn prepare(dir: &Path) {
    for (set, pairs) in pairs() {
        let write = |name: &str, of: &dyn Fn(&Pair) -> [f32; 4]| {
            let (w, h) = (9 * 4, pairs.len().div_ceil(9) * 4);
            let mut data = Vec::with_capacity(w * h * 16);
            for i in 0..w * h {
                let at = i / w / 4 * 9 + i % w / 4;
                let [r, g, b, a] = pairs.get(at).map_or([0.; 4], of);
                let light = |v: f32| v.signum() * v.abs().powf(2.4) * a;
                let pixel = [light(r), light(g), light(b), a];
                data.extend(pixel.iter().flat_map(|v| v.to_ne_bytes()));
            }
            let path = dir.join(format!("{set}_{name}.exr"));
            let (w, h) = (w as u32, h as u32);
            let codec = VideoCodec::Exr(ExrCompression::None);
            let mut settings = EncodeSettings::new(&path, codec, w, h, FrameRate::FPS_30);
            settings.bit_depth = 32;
            settings.alpha = AlphaMode::Premultiplied;
            let frame = CpuFrame {
                width: w,
                height: h,
                format: PixelFormat::Rgba32Float,
                data,
                alpha: AlphaMode::Premultiplied,
                color: ColorInfo::linear_bt709(),
                pixel_aspect: PixelAspect::SQUARE,
            };
            write_image_file(&settings, &path, &frame).expect("write exr");
        };
        write("dst", &|p| p.0);
        write("src", &|p| p.1);
    }
}

/// What AE has for a set of pairs: the set, bits per channel, the mode (`src`, `dst`:
/// the pairs themselves), and the straight colours.
pub fn measured() -> Vec<(char, u32, &'static str, Vec<[f32; 4]>)> {
    let lines = include_str!("blend_depths.txt").lines();
    let lines = lines.filter(|l| !l.starts_with('#') && !l.is_empty());
    let colors = |text: &str| {
        let colors = text.split(',').map(|color| {
            let v: Vec<f32> = color.split(' ').map(|v| v.parse().unwrap()).collect();
            match v[..] {
                [v] => [v, v, v, 1.],
                [r, g, b] => [r, g, b, 1.],
                [r, g, b, a] => [r, g, b, a],
                _ => panic!("{color}"),
            }
        });
        colors.collect()
    };
    let parsed = lines.map(|line| {
        let mut parts = line.splitn(4, '\t');
        let mut part = || parts.next().unwrap();
        let (set, bits, mode) = (part(), part(), part());
        let set = set.chars().next().unwrap();
        (set, bits.parse().unwrap(), mode, colors(part()))
    });
    parsed.collect()
}
