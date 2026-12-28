//! Object ▸ Image Trace: the areas of a picture as outlines, each with one color.
//!
//! In black and white and in grays the edges are where the picture is as dark as that, between its
//! pixels, too. Colors are first made a few; each area of one of them goes a pixel under those that
//! are drawn after it, so that nothing is seen between two.

use bae_model::outline::{Contour, Outline};
use bae_vector::kurbo::Point;
use bae_vector::trace::contours;

use crate::fit;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// What is darker than this, 0 to 1, is black.
    BlackWhite {
        threshold: f64,
    },
    /// So many grays.
    Gray {
        levels: usize,
    },
    Color {
        colors: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub mode: Mode,
    /// 0 to 1: how near the outlines are to the pixels.
    pub paths: f64,
    /// 0 to 1: how much of a turn is a corner; 1: nearly every one.
    pub corners: f64,
    /// Areas of fewer pixels are left out.
    pub noise: f64,
    /// What is white is not there.
    pub without_white: bool,
}

impl Default for Options {
    /// (Illustrator's.)
    fn default() -> Self {
        Options {
            mode: Mode::BlackWhite {
                threshold: 128.0 / 255.0,
            },
            paths: 0.5,
            corners: 0.75,
            noise: 25.0,
            without_white: false,
        }
    }
}

/// An area of the picture: its outline (filled where it is an odd number of times), a pixel a
/// point from the left top corner.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub outline: Outline,
    /// Red, green and blue, 0 to 1.
    pub color: [f64; 3],
}

const WHITE: [f64; 3] = [1.0; 3];
/// More than so many shapes are one: which is in which is not looked for.
const MANY: usize = 3000;

/// `pixels`: straight RGBA, 8 bits each, `w` by `h`; what can be seen through is on white. The
/// lowest first.
pub fn trace(pixels: &[u8], [w, h]: [usize; 2], options: &Options) -> Vec<Region> {
    if w == 0 || h == 0 || pixels.len() < w * h * 4 {
        return Vec::new();
    }
    let on_white = |p: &[u8; 4]| {
        let part = f64::from(p[3]) / 255.0;
        [0, 1, 2].map(|i| 1.0 - part * (1.0 - f64::from(p[i]) / 255.0))
    };
    let all = pixels.as_chunks::<4>().0.iter().take(w * h);
    let colors: Vec<[f64; 3]> = all.map(on_white).collect();
    match options.mode {
        Mode::BlackWhite { threshold } => {
            let dark = darkness(&colors);
            let mut out = Vec::new();
            if !options.without_white {
                out.push(whole([w, h], WHITE));
            }
            let edge = 1.0 - threshold.clamp(0.0, 1.0);
            out.extend(shapes(&dark, [w, h], edge, options, [0.0; 3]));
            out
        }
        Mode::Gray { levels } => grays(&colors, [w, h], levels.clamp(2, 256), options),
        Mode::Color { colors: count } => {
            let count = count.clamp(2, 256);
            areas(&colors, [w, h], count, options)
        }
    }
}

fn darkness(colors: &[[f64; 3]]) -> Vec<f32> {
    let dark = |[r, g, b]: &[f64; 3]| (1.0 - (0.3 * r + 0.59 * g + 0.11 * b)) as f32;
    colors.iter().map(dark).collect()
}

fn whole([w, h]: [usize; 2], color: [f64; 3]) -> Region {
    let (w, h) = (w as f64, h as f64);
    let corners = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]];
    Region {
        outline: Outline::new(vec![Contour {
            closed: true,
            anchors: corners.map(bae_model::outline::Anchor::corner).to_vec(),
        }]),
        color,
    }
}

type Ring = Vec<[f64; 2]>;

fn area(ring: &Ring) -> f64 {
    let next = ring.iter().cycle().skip(1);
    let both = ring.iter().zip(next);
    both.map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f64>() / 2.0
}

/// `ring` as a few curves.
fn smooth(ring: &Ring, options: &Options, least: f64) -> Option<Contour> {
    let points: Vec<Point> = ring.iter().map(|p| Point::new(p[0], p[1])).collect();
    // (From a quarter of a pixel to four of them.)
    let error = 4f64
        .powf(1.0 - 2.0 * options.paths.clamp(0.0, 1.0))
        .max(least);
    let corner = 1.45 * options.corners.clamp(0.0, 1.0) - 0.6;
    let is = fit::along_with(&points, error, true, corner);
    (is.anchors.len() > 1).then_some(is)
}

/// Where `field` is `edge` at least: each piece with the holes in it.
fn shapes(
    field: &[f32],
    [w, h]: [usize; 2],
    edge: f64,
    options: &Options,
    color: [f64; 3],
) -> Vec<Region> {
    let rings = contours(field, w, h, edge as f32).into_iter();
    let mut rings: Vec<(f64, Ring)> = rings.map(|r| (area(&r).abs(), r)).collect();
    rings.retain(|(area, _)| *area >= options.noise.max(1.0));
    rings.sort_by(|a, b| b.0.total_cmp(&a.0));
    let curves = |ring: &Ring| smooth(ring, options, 0.0);
    if rings.len() > MANY {
        let all = rings.iter().filter_map(|(_, r)| curves(r)).collect();
        return vec![Region {
            outline: Outline::new(all),
            color,
        }];
    }
    // The smallest that each is in; those in an odd number of others are holes.
    let boxes: Vec<[f64; 4]> = rings.iter().map(|(_, ring)| around(ring)).collect();
    let mut deep: Vec<(usize, Option<usize>)> = Vec::with_capacity(rings.len());
    for (i, (_, ring)) in rings.iter().enumerate() {
        let at = ring[0];
        let mut within = (0, None);
        for k in (0..i).rev() {
            let [x0, y0, x1, y1] = boxes[k];
            let near = x0 <= at[0] && at[0] <= x1 && y0 <= at[1] && at[1] <= y1;
            if near && contains(&rings[k].1, at) {
                within = (deep[k].0 + 1, Some(k));
                break;
            }
        }
        deep.push(within);
    }
    let mut out: Vec<(usize, Vec<Contour>)> = Vec::new();
    let mut place = vec![None; rings.len()];
    for (i, (_, ring)) in rings.iter().enumerate() {
        let Some(contour) = curves(ring) else {
            continue;
        };
        match deep[i] {
            (d, Some(within)) if d % 2 == 1 => {
                if let Some(at) = place[within] {
                    let all: &mut (usize, Vec<Contour>) = &mut out[at];
                    all.1.push(contour);
                }
            }
            _ => {
                place[i] = Some(out.len());
                out.push((i, vec![contour]));
            }
        }
    }
    let region = |(_, contours)| Region {
        outline: Outline::new(contours),
        color,
    };
    out.into_iter().map(region).collect()
}

fn around(ring: &Ring) -> [f64; 4] {
    let start = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    ring.iter().fold(start, |[x0, y0, x1, y1], [x, y]| {
        [x0.min(*x), y0.min(*y), x1.max(*x), y1.max(*y)]
    })
}

fn contains(ring: &Ring, [x, y]: [f64; 2]) -> bool {
    let next = ring.iter().cycle().skip(1);
    let mut inside = false;
    for (a, b) in ring.iter().zip(next) {
        if (a[1] > y) != (b[1] > y) && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
    }
    inside
}

/// The darker ones lie on the lighter ones.
fn grays(colors: &[[f64; 3]], size: [usize; 2], levels: usize, options: &Options) -> Vec<Region> {
    let dark = darkness(colors);
    // How dark what is between two edges is, all in all.
    let mut sums = vec![(0.0, 0usize); levels];
    let level = |v: f32| ((f64::from(v) * levels as f64) as usize).min(levels - 1);
    for v in &dark {
        let sum = &mut sums[level(*v)];
        *sum = (sum.0 + f64::from(*v), sum.1 + 1);
    }
    let mut out = Vec::new();
    let mut lowest = true;
    for (i, (sum, count)) in sums.into_iter().enumerate() {
        if count == 0 {
            continue;
        }
        let gray = [1.0 - sum / count as f64; 3];
        let edge = i as f64 / levels as f64;
        let is_white = gray[0] > 0.98;
        match std::mem::take(&mut lowest) {
            _ if is_white && options.without_white => {}
            true => out.push(whole(size, gray)),
            false => out.extend(shapes(&dark, size, edge, options, gray)),
        }
    }
    out
}

// ---------------------------------------------------------------- colors

/// At most `count` colors that are near those there are: the box of all of them is cut in two where
/// it is widest, again and again, and then each goes to the middle of what is nearest to it.
fn palette(colors: &[[f64; 3]], count: usize) -> Vec<[f64; 3]> {
    use std::collections::HashMap;
    // (Alike ones are one, with their number.)
    let mut bins: HashMap<[u8; 3], ([f64; 3], f64)> = HashMap::new();
    for color in colors {
        let bin = bins.entry(color.map(|v| (v * 63.0) as u8)).or_default();
        (0..3).for_each(|i| bin.0[i] += color[i]);
        bin.1 += 1.0;
    }
    let mut all: Vec<([u8; 3], [f64; 3], f64)> = bins
        .into_iter()
        .map(|(key, (sum, n))| (key, sum.map(|v| v / n), n))
        .collect();
    // (In one order, whoever counts them.)
    all.sort_by_key(|(key, ..)| *key);
    let mut boxes: Vec<Vec<([f64; 3], f64)>> =
        vec![all.iter().map(|(_, color, n)| (*color, *n)).collect()];
    let spread = |of: &[([f64; 3], f64)]| {
        let weight: f64 = of.iter().map(|(_, n)| n).sum();
        let each = [0, 1, 2].map(|i| {
            let mean = of.iter().map(|(c, n)| c[i] * n).sum::<f64>() / weight;
            of.iter()
                .map(|(c, n)| (c[i] - mean).powi(2) * n)
                .sum::<f64>()
        });
        let widest = (0..3).max_by(|a, b| each[*a].total_cmp(&each[*b]));
        (each.iter().sum::<f64>(), widest.unwrap_or(0))
    };
    while boxes.len() < count {
        let far = |i: usize| spread(&boxes[i]).0;
        let next = (0..boxes.len()).max_by(|a, b| far(*a).total_cmp(&far(*b)));
        let Some(i) = next.filter(|i| far(*i) > 1e-9 && boxes[*i].len() > 1) else {
            break;
        };
        let mut one = boxes.swap_remove(i);
        let axis = spread(&one).1;
        one.sort_by(|a, b| a.0[axis].total_cmp(&b.0[axis]));
        let weight: f64 = one.iter().map(|(_, n)| n).sum();
        let mean = one.iter().map(|(c, n)| c[axis] * n).sum::<f64>() / weight;
        let cut = one.partition_point(|(c, _)| c[axis] < mean);
        let other = one.split_off(cut.clamp(1, one.len() - 1));
        boxes.extend([one, other]);
    }
    let middle = |of: &[([f64; 3], f64)]| {
        let weight: f64 = of.iter().map(|(_, n)| n).sum();
        [0, 1, 2].map(|i| of.iter().map(|(c, n)| c[i] * n).sum::<f64>() / weight.max(1e-9))
    };
    let mut found: Vec<[f64; 3]> = boxes.iter().map(|of| middle(of)).collect();
    for _ in 0..6 {
        let mut sums = vec![([0.0; 3], 0.0); found.len()];
        for (_, color, n) in &all {
            let sum = &mut sums[nearest(&found, color)];
            (0..3).for_each(|i| sum.0[i] += color[i] * n);
            sum.1 += n;
        }
        for (color, (sum, n)) in found.iter_mut().zip(sums) {
            if n > 0.0 {
                *color = sum.map(|v| v / n);
            }
        }
    }
    found
}

fn nearest(all: &[[f64; 3]], color: &[f64; 3]) -> usize {
    let far = |other: &[f64; 3]| -> f64 {
        let each = other.iter().zip(color).zip([0.3, 0.59, 0.11]);
        each.map(|((a, b), part)| (a - b).powi(2) * part).sum()
    };
    let each = all.iter().map(far).enumerate();
    each.min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(0, |(i, _)| i)
}

/// Pixels of one color that touch.
struct Patch {
    label: usize,
    count: usize,
    /// Columns and rows, the last ones too.
    from: [usize; 2],
    to: [usize; 2],
}

/// Which patch each pixel is of.
fn patches(labels: &[usize], [w, h]: [usize; 2]) -> (Vec<u32>, Vec<Patch>) {
    let mut of = vec![u32::MAX; labels.len()];
    let mut all: Vec<Patch> = Vec::new();
    let mut open = Vec::new();
    for start in 0..labels.len() {
        if of[start] != u32::MAX {
            continue;
        }
        let (id, label) = (all.len() as u32, labels[start]);
        let mut patch = Patch {
            label,
            count: 0,
            from: [start % w, start / w],
            to: [start % w, start / w],
        };
        of[start] = id;
        open.push(start);
        while let Some(at) = open.pop() {
            let (x, y) = (at % w, at / w);
            patch.count += 1;
            patch.from = [patch.from[0].min(x), patch.from[1].min(y)];
            patch.to = [patch.to[0].max(x), patch.to[1].max(y)];
            for next in beside(at, [w, h]) {
                if of[next] == u32::MAX && labels[next] == label {
                    of[next] = id;
                    open.push(next);
                }
            }
        }
        all.push(patch);
    }
    (of, all)
}

/// The pixels left, right, above and below of this one.
fn beside(at: usize, [w, h]: [usize; 2]) -> impl Iterator<Item = usize> {
    let (x, y) = (at % w, at / w);
    let all = [
        (x > 0).then(|| at - 1),
        (x + 1 < w).then(|| at + 1),
        (y > 0).then(|| at - w),
        (y + 1 < h).then(|| at + w),
    ];
    all.into_iter().flatten()
}

/// Patches of fewer than `least` pixels get the color of what is around them.
fn without_noise(labels: &mut [usize], size: [usize; 2], least: usize) {
    for _ in 0..8 {
        let (of, all) = patches(labels, size);
        // Which colors are beside each small one, how often.
        let mut near: Vec<Vec<(usize, usize)>> = vec![Vec::new(); all.len()];
        for (at, id) in of.iter().enumerate() {
            let patch = &all[*id as usize];
            if patch.count >= least {
                continue;
            }
            for next in beside(at, size) {
                let other = &all[of[next] as usize];
                if of[next] == *id {
                    continue;
                }
                // (A large one counts more: the small ones do not only swap.)
                let much = if other.count >= least { 1000 } else { 1 };
                let list = &mut near[*id as usize];
                match list.iter_mut().find(|(label, _)| *label == other.label) {
                    Some((_, n)) => *n += much,
                    None => list.push((other.label, much)),
                }
            }
        }
        let most = |list: &Vec<(usize, usize)>| list.iter().max_by_key(|(_, n)| *n).map(|l| l.0);
        let new: Vec<Option<usize>> = near.iter().map(most).collect();
        let mut changed = false;
        for (label, id) in labels.iter_mut().zip(&of) {
            if let Some(now) = new[*id as usize] {
                changed |= *label != now;
                *label = now;
            }
        }
        if !changed {
            break;
        }
    }
}

fn areas(colors: &[[f64; 3]], [w, h]: [usize; 2], count: usize, options: &Options) -> Vec<Region> {
    let palette = palette(colors, count);
    let mut labels: Vec<usize> = colors.iter().map(|c| nearest(&palette, c)).collect();
    without_noise(&mut labels, [w, h], options.noise.max(1.0) as usize);
    let (of, all) = patches(&labels, [w, h]);
    // The larger ones are lower.
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by_key(|i| std::cmp::Reverse(all[*i].count));
    let mut rank = vec![0; all.len()];
    for (at, i) in order.iter().enumerate() {
        rank[*i] = at;
    }
    let is_white = |color: &[f64; 3]| color.iter().all(|v| *v > 0.98);
    let mut out = Vec::new();
    for id in order {
        let patch = &all[id];
        let color = palette[patch.label];
        if options.without_white && is_white(&color) {
            continue;
        }
        // Its pixels, and those beside them that something else will lie on.
        let from = patch.from.map(|v| v.saturating_sub(1));
        let to = [(patch.to[0] + 1).min(w - 1), (patch.to[1] + 1).min(h - 1)];
        let size = [to[0] - from[0] + 1, to[1] - from[1] + 1];
        let mut field = vec![0f32; size[0] * size[1]];
        for (i, v) in field.iter_mut().enumerate() {
            let at = (from[1] + i / size[0]) * w + from[0] + i % size[0];
            let own = of[at] as usize == id;
            let below = || {
                let other = of[at] as usize;
                let hidden = options.without_white && is_white(&palette[all[other].label]);
                rank[other] > rank[id]
                    && !hidden
                    && beside(at, [w, h]).any(|next| of[next] as usize == id)
            };
            *v = f32::from(u8::from(own || below()));
        }
        let rings = contours(&field, size[0], size[1], 0.5).into_iter();
        let mut rings: Vec<Ring> = rings
            .map(|ring| {
                let moved = ring.into_iter();
                moved
                    .map(|[x, y]| [x + from[0] as f64, y + from[1] as f64])
                    .collect()
            })
            .collect();
        rings.sort_by(|a, b| area(b).abs().total_cmp(&area(a).abs()));
        // (Its edges are stairs: nearer than this they would be there still.)
        let contours: Vec<Contour> = rings
            .iter()
            .filter_map(|r| smooth(r, options, 0.7))
            .collect();
        if !contours.is_empty() {
            out.push(Region {
                outline: Outline::new(contours),
                color,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::bez_path;
    use bae_vector::kurbo::Shape as _;

    const SIZE: [usize; 2] = [100, 80];

    fn picture(color: impl Fn(f64, f64) -> [u8; 3]) -> Vec<u8> {
        let mut out = Vec::new();
        for y in 0..SIZE[1] {
            for x in 0..SIZE[0] {
                let [r, g, b] = color(x as f64 + 0.5, y as f64 + 0.5);
                out.extend([r, g, b, 255]);
            }
        }
        out
    }

    fn far(x: f64, y: f64) -> f64 {
        (x - 50.0).hypot(y - 40.0)
    }

    fn area_of(region: &Region) -> f64 {
        bez_path(&region.outline).area().abs()
    }

    #[test]
    fn black_and_white_has_shapes_with_holes() {
        // A ring, a dot in it, and a speck.
        let ink = |x: f64, y: f64| {
            let dark = (15.0..30.0).contains(&far(x, y)) || far(x, y) < 6.0;
            if dark || x < 2.0 && y < 2.0 {
                [0; 3]
            } else {
                [255; 3]
            }
        };
        let is = trace(&picture(ink), SIZE, &Options::default());
        assert_eq!(is.len(), 3, "white, the ring, the dot");
        assert_eq!((is[0].color, area_of(&is[0])), (WHITE, 8000.0));
        let ring = &is[1];
        assert_eq!((ring.color, ring.outline.contours.len()), ([0.0; 3], 2));
        let boxed = bez_path(&ring.outline).bounding_box();
        assert!((boxed.width() - 60.0).abs() < 2.0, "{boxed:?}");
        let anchors = ring.outline.anchors().count();
        assert!(anchors <= 24, "round ones need few anchors: {anchors}");
        let only = Options {
            without_white: true,
            ..Options::default()
        };
        assert_eq!(trace(&picture(ink), SIZE, &only).len(), 2);
    }

    #[test]
    fn grays_lie_on_each_other() {
        let steps = |x: f64, _: f64| [(x / 25.0).floor() as u8 * 80; 3];
        let options = Options {
            mode: Mode::Gray { levels: 4 },
            ..Options::default()
        };
        let is = trace(&picture(steps), SIZE, &options);
        assert_eq!(is.len(), 4);
        // (The lightest is all of it, the darkest a quarter.)
        let areas: Vec<f64> = is.iter().map(area_of).collect();
        assert!(areas.windows(2).all(|a| a[0] > a[1]), "{areas:?}");
        assert!((areas[3] - 2000.0).abs() < 60.0, "{areas:?}");
        assert!(is[3].color[0] < 0.01);
    }

    #[test]
    fn colors_are_few_and_without_gaps() {
        // A blue disc on red, on a green ground, with a little noise.
        let color = |x: f64, y: f64| {
            let noise = ((x * 12.99 + y * 78.23).sin() * 9.0).abs() as u8;
            match far(x, y) {
                far if far < 12.0 => [noise, 0, 240],
                far if far < 28.0 => [240, noise, 0],
                _ => [0, 200, noise],
            }
        };
        let options = Options {
            mode: Mode::Color { colors: 3 },
            ..Options::default()
        };
        let is = trace(&picture(color), SIZE, &options);
        assert_eq!(is.len(), 3);
        let main = |region: &Region| {
            let largest = (0..3).max_by(|a, b| region.color[*a].total_cmp(&region.color[*b]));
            largest.unwrap()
        };
        assert_eq!(is.iter().map(main).collect::<Vec<_>>(), [1, 0, 2]);
        // Each lower one goes on under what lies on it: the hole in the red is smaller than the
        // blue in it.
        let holes = is[1].outline.contours.len();
        assert_eq!(holes, 2);
        let hole = Outline::new(vec![is[1].outline.contours[1].clone()]);
        let hole = bez_path(&hole).area().abs();
        assert!(hole < area_of(&is[2]), "{hole} {}", area_of(&is[2]));
    }

    #[test]
    fn nothing_is_traced_of_nothing() {
        assert_eq!(trace(&[], [0, 0], &Options::default()), []);
        assert_eq!(trace(&[0; 8], [10, 10], &Options::default()), []);
    }
}
