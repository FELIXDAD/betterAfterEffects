//! The PF Mask suite: a path of the layer, drawn into the alpha of a world.
//!
//! How AE 26.2.1 draws it (tools/aex-probe, `masks`): every pixel is 16 × 16 cells
//! and a cell counts when the shape touches it, 255 of them are a whole pixel, what
//! the path goes round twice is outside, and the feather is the one of a layer's
//! masks. Neither the box nor the world's origin makes a difference; the path is
//! as small as the resolution makes the layer.

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use after_effects_sys as ae;
use bae_aex_host::ipc::MaskPath;

use crate::host::{load_pixel, store_pixel};
use crate::paths::{bad, bezier, frame, ok, outline, point, segments};

pub(crate) static MASK_SUITE: ae::PF_MaskSuite1 = ae::PF_MaskSuite1 {
    PF_MaskWorldWithPath: Some(mask_world),
};

/// Cells of a pixel, each way.
const CELLS: usize = 16;

/// Mask Feather → the standard deviation of its bell, in pixels: as BAE's own masks
/// (`bae_render::mask::feather_sigma`, AE-CMP-041).
fn sigma(feather: f64) -> f32 {
    const FEW: [f64; 4] = [0.0, 0.764, 1.149, 1.641];
    // (AE's own masks end at 32000.)
    let f = feather.clamp(0.0, 32_000.0);
    if f < 3.0 {
        let i = f as usize;
        (FEW[i] + (FEW[i + 1] - FEW[i]) * f.fract()) as f32
    } else {
        (0.3694 * f + 0.533) as f32
    }
}

/// The bell of a feather, from its middle on: three boxes of twice the deviation in a
/// row (`bell` in `mask.wgsl`). All its weights, both ways, are 1.
fn bell(sigma: f32) -> Vec<f32> {
    if sigma < 0.05 {
        return vec![1.0];
    }
    let weight = |i: usize| {
        let t = i as f32 / (2.0 * sigma);
        if t < 0.5 {
            0.75 - t * t
        } else {
            0.5 * (1.5 - t).max(0.0).powi(2)
        }
    };
    let mut half: Vec<f32> = (0..=(3.0 * sigma).ceil() as usize).map(weight).collect();
    let all = half[0] + 2.0 * half[1..].iter().sum::<f32>();
    half.iter_mut().for_each(|w| *w /= all);
    half
}

/// The outline of `path`, `scale` as large, moved by `by`: AE makes 2, 4, 8, … lines
/// of a curve, each about four pixels long.
fn lines(path: &MaskPath, scale: [f64; 2], by: [f64; 2]) -> Vec<[f64; 2]> {
    let placed = |p: [f64; 2]| [p[0] * scale[0] + by[0], p[1] * scale[1] + by[1]];
    let mut out = Vec::new();
    for i in 0..segments(path) {
        let Some(p) = bezier(path, i as ae::A_long).map(|p| p.map(placed)) else {
            continue;
        };
        if out.is_empty() {
            out.push(p[0]);
        }
        let straight = p[0] == p[1] && p[2] == p[3];
        let length: f64 = p
            .windows(2)
            .map(|p| (p[1][0] - p[0][0]).hypot(p[1][1] - p[0][1]))
            .sum();
        let steps = if straight {
            1
        } else {
            ((length / 4.0).min(512.0).ceil() as usize).next_power_of_two()
        };
        out.extend((1..steps).map(|k| point(&p, k as f64 / steps as f64)));
        out.push(p[3]);
    }
    out.retain(|p| p[0].is_finite() && p[1].is_finite());
    out
}

/// What a level line goes through: from where to where, how many times over (0: once).
type Spans = Vec<(u32, f64, f64)>;

/// The spans of a line from where it crosses the outline, and which way that goes.
fn spans(crossings: &mut [(f64, i32)], out: &mut Spans) {
    out.clear();
    crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut winding, mut begun) = (0i32, Vec::new());
    for &(x, way) in crossings.iter() {
        let before = winding.abs();
        winding += way;
        if winding.abs() > before {
            begun.push(x);
        } else if let Some(from) = begun.pop()
            && x > from
        {
            out.push((begun.len() as u32, from, x));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
}

/// How much of each pixel the closed outline `at` covers, of a picture `size` large.
fn covered(at: &[[f64; 2]], size: [usize; 2]) -> Vec<f32> {
    let [w, h] = size;
    let mut counts = vec![0i32; w * h];
    let cells = CELLS as f64;
    // Where each edge between two rows of cells crosses the outline.
    let mut crossings: Vec<Vec<(f64, i32)>> = vec![Vec::new(); h * CELLS + 1];
    for (i, a) in at.iter().enumerate() {
        let b = at[(i + 1) % at.len()];
        let (a, b) = ([a[0] * cells, a[1] * cells], [b[0] * cells, b[1] * cells]);
        let (way, a, b) = if a[1] < b[1] { (1, a, b) } else { (-1, b, a) };
        // (The outline's first line is no edge of it, its last is one: a shape
        // that ends on a line has the cells below it.)
        let first = (a[1].floor() + 1.0).max(0.0) as usize;
        let last = b[1].floor().min((h * CELLS) as f64);
        if last < 0.0 {
            continue;
        }
        let slope = (b[0] - a[0]) / (b[1] - a[1]);
        let lines = crossings.iter_mut().enumerate();
        for (y, crossings) in lines.take(last as usize + 1).skip(first) {
            crossings.push((a[0] + (y as f64 - a[1]) * slope, way));
        }
    }
    let (mut above, mut below) = (Spans::new(), Spans::new());
    spans(&mut crossings[0], &mut above);
    let right = (w * CELLS) as f64;
    for y in 0..h * CELLS {
        spans(&mut crossings[y + 1], &mut below);
        let row = &mut counts[y / CELLS * w..][..w];
        let deepest = above.iter().chain(&below).map(|s| s.0).max();
        for level in deepest.map_or(0..0, |d| 0..d + 1) {
            // What of a row of cells the shape touches between its two lines.
            let of = |spans: &Spans| -> Vec<(f64, f64)> {
                let on = spans.iter().filter(|s| s.0 == level);
                on.map(|s| (s.1, s.2)).collect()
            };
            let (a, b) = (of(&above), of(&below));
            let mut touched: Vec<(f64, f64)> = if a.len() == b.len() {
                let both = a.iter().zip(&b);
                both.map(|(a, b)| (a.0.min(b.0), a.1.max(b.1))).collect()
            } else {
                a.into_iter().chain(b).collect()
            };
            touched.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut done = 0;
            for (from, to) in touched {
                let from = (from.floor().clamp(0.0, right) as usize).max(done);
                let to = (to.floor() + 1.0).clamp(0.0, right) as usize;
                let sign = if level % 2 == 0 { 1 } else { -1 };
                let mut x = from;
                while x < to {
                    let next = to.min((x / CELLS + 1) * CELLS);
                    row[x / CELLS] += sign * (next - x) as i32;
                    x = next;
                }
                done = done.max(to);
            }
        }
        std::mem::swap(&mut above, &mut below);
    }
    let full = (CELLS * CELLS - 1) as i32;
    counts
        .into_iter()
        .map(|n| n.clamp(0, full) as f32 / full as f32)
        .collect()
}

/// `from`, rows of `width`, each blurred with a bell: what is `reach` in from its ends.
fn blurred(from: &[f32], width: usize, half: &[f32]) -> Vec<f32> {
    let reach = half.len() - 1;
    let mut out = Vec::with_capacity(from.len());
    for row in from.chunks_exact(width) {
        out.extend((reach..width - reach).map(|x| {
            let sides = half.iter().enumerate().skip(1);
            row[x] * half[0]
                + sides
                    .map(|(i, w)| (row[x - i] + row[x + i]) * w)
                    .sum::<f32>()
        }));
    }
    out
}

fn turned(from: &[f32], width: usize) -> Vec<f32> {
    let height = from.len() / width.max(1);
    (0..width)
        .flat_map(|x| (0..height).map(move |y| from[y * width + x]))
        .collect()
}

/// The widest bell that is made in full size. (What it brings in beside the picture,
/// and the time, grow with it: AE's feather goes up to 32000 pixels.)
const WIDEST: f32 = 32.0;

/// `from`, rows of `width`, each `times` as long and cut to `to`: between the middles
/// of two of its pixels, some of both.
fn stretched(from: &[f32], width: usize, times: usize, to: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(from.len() / width.max(1) * to);
    for row in from.chunks_exact(width) {
        out.extend((0..to).map(|x| {
            let at = ((x as f32 + 0.5) / times as f32 - 0.5).max(0.0);
            let left = at as usize;
            let right = (left + 1).min(width - 1);
            row[left] + (row[right] - row[left]) * at.fract()
        }));
    }
    out
}

/// How much of each pixel of a picture `size` large is inside `path`, `scale` as large.
fn coverage(path: &MaskPath, scale: f64, size: [usize; 2], feather: [f64; 2]) -> Vec<f32> {
    let sigma = feather.map(sigma);
    // A wide feather leaves nothing small: it is made of a smaller picture.
    let less = sigma.map(|s| ((s / WIDEST).ceil().max(1.0) as usize).next_power_of_two());
    let bells = [0, 1].map(|k| bell(sigma[k] / less[k] as f32));
    let small = [0, 1].map(|k| size[k] / less[k] + usize::from(less[k] > 1));
    // The feather brings in what is beside the picture.
    let [rx, ry] = [bells[0].len() - 1, bells[1].len() - 1];
    let [w, h] = [small[0] + 2 * rx, small[1] + 2 * ry];
    let scale = less.map(|l| scale / l as f64);
    let mut cover = covered(&lines(path, scale, [rx as f64, ry as f64]), [w, h]);
    if rx > 0 {
        cover = blurred(&cover, w, &bells[0]);
    }
    if less[0] > 1 {
        cover = stretched(&cover, small[0], less[0], size[0]);
    }
    if ry > 0 {
        let mut down = blurred(&turned(&cover, size[0]), h, &bells[1]);
        if less[1] > 1 {
            down = stretched(&down, small[1], less[1], size[1]);
        }
        cover = turned(&down, size[1]);
    }
    cover
}

/// PF_MaskWorldWithPath: the world's alpha, times how much of each pixel is inside the
/// path; its colours stay.
unsafe extern "C" fn mask_world(
    effect_ref: ae::PF_ProgPtr,
    path: *mut ae::PF_PathOutlinePtr,
    feather_x: ae::PF_FpLong,
    feather_y: ae::PF_FpLong,
    invert: ae::PF_Boolean,
    opacity: ae::PF_FpLong,
    _: ae::PF_Quality,
    world: *mut ae::PF_EffectWorld,
    _: *mut ae::PF_Rect,
) -> ae::A_Err {
    // SAFETY: the plug-in's call, its handle and its world.
    let (frame, path, world) = unsafe {
        let path = path.as_ref().and_then(|p| outline(*p));
        (frame(effect_ref), path, world.as_ref())
    };
    let (Some(frame), Some(path), Some(world)) = (frame, path, world) else {
        return bad() as ae::A_Err;
    };
    let (w, h) = (world.width.max(0), world.height.max(0));
    if world.data.is_null() || w == 0 || h == 0 {
        return bad() as ae::A_Err;
    }
    let feather = [feather_x, feather_y].map(|f| if f.is_finite() { f } else { 0.0 });
    let opacity = opacity.clamp(0.0, 1.0) as f32;
    let cover = coverage(path, frame.when.scale, [w as usize, h as usize], feather);
    for (i, cover) in cover.into_iter().enumerate() {
        let inside = if invert != 0 { 1.0 - cover } else { cover };
        // (AE keeps it in a byte.)
        let part = (inside * 255.0 * opacity).round() / 255.0;
        if part < 1.0 {
            let (x, y) = (i as i32 % w, i as i32 / w);
            // SAFETY: inside the plug-in's world.
            unsafe {
                let mut v = load_pixel(world, x, y);
                v[0] *= part;
                store_pixel(world, x, y, v);
            }
        }
    }
    ok() as ae::A_Err
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [usize; 2] = [160, 130];

    /// A closed path: each point with its handles, before and after it.
    fn path(points: &[[f64; 6]]) -> MaskPath {
        MaskPath {
            id: 1,
            name: "Mask 1".into(),
            closed: true,
            inverted: false,
            mode: ae::PF_MaskMode_ADD as u8,
            vertices: points.to_vec(),
            opacity: 100.0,
            feather: [0.0; 2],
            expansion: 0.0,
            linear_falloff: false,
            feathers: Vec::new(),
        }
    }

    fn corners(points: &[[f64; 2]]) -> MaskPath {
        let points: Vec<_> = points
            .iter()
            .map(|[x, y]| [*x, *y, 0.0, 0.0, 0.0, 0.0])
            .collect();
        path(&points)
    }

    /// From (`x`, `y`) on, along a row or down a column, no more than `off` from what
    /// AE has there (of 255).
    fn same(cover: &[f32], down: bool, [x, y]: [usize; 2], ae: &[i32], off: i32) {
        let got: Vec<i32> = (0..ae.len())
            .map(|i| if down { [x, y + i] } else { [x + i, y] })
            .map(|[x, y]| (cover[y * SIZE[0] + x] * 255.0).round() as i32)
            .collect();
        let far = got.iter().zip(ae).any(|(a, b)| (a - b).abs() > off);
        assert!(!far, "at {x}, {y}: {got:?}, in AE {ae:?}");
    }

    /// What AE 26.2.1 makes of the paths of the probe's scenes 8, 118, 120, 136, 138.
    #[test]
    fn a_path_covers_what_it_covers_in_ae() {
        let plain = |path: &MaskPath, scale| coverage(path, scale, SIZE, [0.0; 2]);
        let cover = plain(&corners(&[[20.0, 20.0], [120.0, 20.0], [70.0, 120.0]]), 1.0);
        same(&cover, false, [39, 60], &[0, 200, 255, 255], 0);
        same(&cover, false, [97, 60], &[255, 255, 207, 1, 0], 0);
        same(&cover, true, [70, 116], &[255, 255, 207, 80, 0], 0);
        // A box that ends on whole pixels: the row below it is touched.
        let four = [[50.0, 30.0], [120.0, 30.0], [120.0, 60.0], [50.0, 60.0]];
        let cover = plain(&corners(&four), 1.0);
        same(&cover, false, [48, 60], &[0, 0, 16, 16], 0);
        same(&cover, false, [118, 60], &[16, 16, 1, 0], 0);
        // A curve, and one at half the resolution.
        let cover = plain(
            &path(&[
                [60.0, 30.0, 0.0, 0.0, 40.0, -30.0],
                [100.0, 50.0, 0.0, 0.0, 0.0, 0.0],
                [60.0, 70.0, 0.0, 0.0, 0.0, 0.0],
            ]),
            1.0,
        );
        let ae = [0, 0, 23, 79, 112, 141, 145, 144, 130, 92, 38, 0, 0];
        same(&cover, false, [75, 20], &ae, 0);
        let cover = plain(
            &path(&[
                [20.0, 20.0, 0.0, 0.0, 0.0, 0.0],
                [120.0, 30.0, -20.0, -30.0, 0.0, 0.0],
                [70.0, 120.0, 0.0, 0.0, 0.0, 0.0],
            ]),
            0.5,
        );
        same(&cover, false, [13, 20], &[0, 0, 200, 255, 255], 0);
        same(&cover, false, [54, 20], &[255, 255, 238, 17, 0, 0], 0);
        // What it goes round twice is outside. (Beside a crossing, a cell or two.)
        let star = [
            [80.0, 10.0],
            [115.0, 115.0],
            [22.0, 50.0],
            [138.0, 50.0],
            [45.0, 115.0],
        ];
        let cover = plain(&corners(&star), 1.0);
        same(&cover, false, [34, 60], &[0, 0, 53, 217, 255, 255], 0);
        same(&cover, false, [61, 60], &[255, 255, 56, 0, 0], 21);
    }

    #[test]
    fn a_feather_is_the_one_of_ae() {
        let path = corners(&[[20.0, 20.0], [120.0, 20.0], [70.0, 120.0]]);
        let cover = coverage(&path, 1.0, SIZE, [10.0; 2]);
        let ae = [
            247, 243, 237, 229, 218, 205, 189, 171, 152, 131, 111, 91, 72, 55, 40, 28, 19, 11, 6, 3,
        ];
        same(&cover, false, [90, 60], &ae, 3);
        let cover = coverage(&path, 1.0, SIZE, [0.0, 12.0]);
        let ae = [
            254, 252, 251, 247, 243, 237, 229, 219, 206, 191, 175, 157, 138, 119, 100, 82, 65, 50,
        ];
        same(&cover, true, [70, 106], &ae, 3);
    }

    /// A wide feather made of a smaller picture is the same to a level or two, and the
    /// widest there is takes no more than the picture.
    #[test]
    fn a_wide_feather_is_made_of_a_smaller_picture() {
        let path = corners(&[[20.0, 20.0], [120.0, 20.0], [70.0, 120.0]]);
        // The first that is: twice as small.
        let feather = f64::from(WIDEST) / 0.3694 + 5.0;
        let cover = coverage(&path, 1.0, SIZE, [feather; 2]);
        let bell = bell(sigma(feather));
        let r = bell.len() - 1;
        let [w, h] = [SIZE[0] + 2 * r, SIZE[1] + 2 * r];
        let whole = covered(&lines(&path, [1.0; 2], [r as f64; 2]), [w, h]);
        let whole = blurred(&whole, w, &bell);
        let whole = turned(&blurred(&turned(&whole, SIZE[0]), h, &bell), SIZE[1]);
        let far = |(a, b): (&f32, &f32)| (a - b).abs() * 255.0;
        let off = cover.iter().zip(&whole).map(far).fold(0.0, f32::max);
        assert!(off < 1.0, "{off} of 255");
        assert!(whole.iter().any(|c| *c > 0.2));

        let began = std::time::Instant::now();
        let picture = [1920, 1080];
        let cover = coverage(&path, 1.0, picture, [32_000.0, 5_000.0]);
        assert_eq!(cover.len(), picture[0] * picture[1]);
        assert!(cover.iter().all(|c| *c < 0.01), "spread very thin");
        let took = began.elapsed();
        assert!(took.as_secs() < 10, "{took:?}");
    }

    /// Of any size and nowhere: no more than there is a picture for.
    #[test]
    fn paths_of_no_use_are_no_trouble() {
        let of = |points: &[[f64; 2]]| coverage(&corners(points), 1.0, SIZE, [0.0; 2]);
        let none = |cover: Vec<f32>| cover.iter().all(|c| *c == 0.0);
        assert!(none(of(&[])));
        assert!(none(of(&[[5.0, 5.0]])));
        assert!(none(of(&[[5.0, 5.0], [50.0, 50.0]])));
        assert!(none(of(&[[-90.0, -90.0], [-20.0, -90.0], [-20.0, -20.0]])));
        let far = [[-1e9, -1e9], [1e9, -1e9], [1e9, 1e9], [-1e9, 1e9]];
        assert!(of(&far).iter().all(|c| *c == 1.0));
        of(&[[f64::NAN, 3.0], [1e300, 1e300], [f64::INFINITY, 9.0]]);
    }
}
