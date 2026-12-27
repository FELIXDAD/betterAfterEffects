//! What is selected: how much of each pixel, 0 to 255. It is in no project: whoever has selected
//! something tells the commands (`docs/spec/photo-model.md` §1).

use bae_blocks::Blocks;
use bae_model::making::fail;
use bae_model::{BlockName, CommandError};
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::brush::Area;
use crate::tiles::SIDE;

const SIDE_: usize = SIDE as usize;
const PIXELS: usize = SIDE_ * SIDE_;
/// A pixel is as many lines when its edge is smooth.
const LINES: usize = 16;

/// In pixels of the document.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// The whole canvas.
    All,
    /// Left, top, right, bottom: whole pixels.
    Rectangle([f64; 4]),
    /// The rectangle around it: left, top, right, bottom.
    Ellipse([f64; 4]),
    /// Its corners, x and y; it is closed.
    Polygon(Vec<[f64; 2]>),
    /// As a mask: tiles of 256 × 256 of one channel of 8 bits, from the document's corner 0, 0.
    Pixels(Vec<Tile>),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
pub struct Tile {
    /// Column and row.
    pub at: [i32; 2],
    /// The name of a block in the store (32 hexadecimal digits); nothing: all of it is selected.
    #[serde(default)]
    pub block: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum How {
    #[default]
    Add,
    Subtract,
    Intersect,
}

/// One after the other makes a selection.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
pub struct Part {
    #[serde(flatten)]
    pub shape: Shape,
    /// What it does with those before (default add).
    #[serde(default)]
    pub how: How,
    /// Pixels: how soft its edge is.
    #[serde(default)]
    pub feather: f64,
    /// Its edge is hard: a pixel is selected or not.
    #[serde(default)]
    pub hard: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Many {
    /// All of the tile.
    All,
    Some(Arc<[u8]>),
}

impl Many {
    fn of(pixels: Vec<u8>) -> Option<Self> {
        if pixels.iter().all(|v| *v == 0) {
            return None;
        }
        let all = pixels.iter().all(|v| *v == 255);
        Some(if all {
            Many::All
        } else {
            Many::Some(pixels.into())
        })
    }

    fn pixels(&self) -> Vec<u8> {
        match self {
            Many::All => vec![255; PIXELS],
            Many::Some(pixels) => pixels.to_vec(),
        }
    }
}

/// How much of each pixel of the document is selected.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    tiles: FxHashMap<[i32; 2], Many>,
}

impl Selection {
    /// `canvas`: nothing is selected outside.
    pub fn of(parts: &[Part], canvas: Area, blocks: &Blocks) -> Result<Self, CommandError> {
        let mut all = Selection::default();
        for part in parts {
            if !(0.0..=1000.0).contains(&part.feather) {
                return Err(fail("an edge is 0 to 1000 pixels soft"));
            }
            let mut one = shape(&part.shape, part.hard, canvas, blocks)?;
            if part.feather > 0.0 {
                one = one.softer(part.feather, canvas);
            }
            all = all.with(&one, part.how);
        }
        Ok(all)
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    pub fn with(&self, other: &Selection, how: How) -> Selection {
        let mut places: Vec<[i32; 2]> = self
            .tiles
            .keys()
            .chain(other.tiles.keys())
            .copied()
            .collect();
        places.sort_unstable();
        places.dedup();
        let one = |at: [i32; 2]| {
            let (a, b) = (self.tiles.get(&at), other.tiles.get(&at));
            let many = match (a, b, how) {
                (None, None, _) | (None, Some(_), How::Subtract | How::Intersect) => None,
                (Some(_), None, How::Intersect) => None,
                (Some(a), None, _) => Some(a.clone()),
                (None, Some(b), How::Add) => Some(b.clone()),
                (Some(Many::All), Some(_), How::Add) | (Some(_), Some(Many::All), How::Add) => {
                    Some(Many::All)
                }
                (Some(_), Some(Many::All), How::Subtract) => None,
                (Some(a), Some(Many::All), How::Intersect) => Some(a.clone()),
                (Some(Many::All), Some(b), How::Intersect) => Some(b.clone()),
                (Some(a), Some(b), how) => {
                    let mut out = a.pixels();
                    for (a, b) in out.iter_mut().zip(b.pixels()) {
                        // (As much as the larger, or the smaller, of both: an edge that two have
                        // in common stays smooth.)
                        *a = match how {
                            How::Add => (*a).max(b),
                            How::Subtract => (*a).min(255 - b),
                            How::Intersect => (*a).min(b),
                        };
                    }
                    Many::of(out)
                }
            };
            many.map(|many| (at, many))
        };
        Selection {
            tiles: places.into_par_iter().filter_map(one).collect(),
        }
    }

    /// All that is not selected.
    pub fn inverse(&self, canvas: Area) -> Selection {
        whole(canvas).with(self, How::Subtract)
    }

    /// How much of a pixel is selected.
    pub fn at(&self, [x, y]: [i32; 2]) -> u8 {
        let side = i32::from(SIDE);
        match self.tiles.get(&[x.div_euclid(side), y.div_euclid(side)]) {
            None => 0,
            Some(Many::All) => 255,
            Some(Many::Some(pixels)) => {
                pixels[(y.rem_euclid(side) * side + x.rem_euclid(side)) as usize]
            }
        }
    }

    /// The pixels that have any of it: from and to.
    pub fn bounds(&self) -> Option<Area> {
        let side = i32::from(SIDE);
        let one = |([x, y], many): (&[i32; 2], &Many)| {
            let corner = [x * side, y * side];
            let Many::Some(pixels) = many else {
                return Area {
                    from: corner,
                    to: corner.map(|v| v + side),
                };
            };
            let some = |i: usize| pixels[i] > 0;
            let rows = (0..SIDE_).filter(|y| (0..SIDE_).any(|x| some(y * SIDE_ + x)));
            let columns = (0..SIDE_).filter(|x| (0..SIDE_).any(|y| some(y * SIDE_ + x)));
            let (rows, columns): (Vec<_>, Vec<_>) = (rows.collect(), columns.collect());
            let end = |all: &[usize]| {
                let last = all.last().map_or(0, |v| v + 1);
                [all.first().copied().unwrap_or(0) as i32, last as i32]
            };
            let ([left, right], [top, bottom]) = (end(&columns), end(&rows));
            Area {
                from: [corner[0] + left, corner[1] + top],
                to: [corner[0] + right, corner[1] + bottom],
            }
        };
        self.tiles.iter().map(one).reduce(|a, b| Area {
            from: [0, 1].map(|i| a.from[i].min(b.from[i])),
            to: [0, 1].map(|i| a.to[i].max(b.to[i])),
        })
    }

    /// The tiles of a layer whose pixels begin at `at` that have any of it.
    pub fn places(&self, at: [i32; 2]) -> Vec<[i32; 2]> {
        let side = i32::from(SIDE);
        let mut places: Vec<[i32; 2]> = Vec::new();
        for [x, y] in self.tiles.keys() {
            let ends = |v: i32, at: i32| {
                let from = v * side - at;
                from.div_euclid(side)..=(from + side - 1).div_euclid(side)
            };
            for y in ends(*y, at[1]) {
                places.extend(ends(*x, at[0]).map(|x| [x, y]));
            }
        }
        places.sort_unstable();
        places.dedup();
        places
    }

    /// All of a tile of that layer is selected.
    pub fn is_whole(&self, tile: [i32; 2], at: [i32; 2]) -> bool {
        let side = i32::from(SIDE);
        let ends = |i: usize| {
            let from = tile[i] * side + at[i];
            from.div_euclid(side)..=(from + side - 1).div_euclid(side)
        };
        let mut all = ends(1).flat_map(|y| ends(0).map(move |x| [x, y]));
        all.all(|at| self.tiles.get(&at) == Some(&Many::All))
    }

    /// As the ink of a stroke that is all there where all is selected, in a tile of that layer.
    /// `None`: nothing is.
    pub fn ink(&self, tile: [i32; 2], at: [i32; 2]) -> Option<Vec<u16>> {
        let side = i32::from(SIDE);
        let mut ink = vec![0u16; PIXELS];
        let corner = [0, 1].map(|i| tile[i] * side + at[i]);
        let mut some = false;
        for (y, line) in ink.as_chunks_mut::<SIDE_>().0.iter_mut().enumerate() {
            let y = corner[1] + y as i32;
            let mut x = 0;
            while x < SIDE_ {
                // As far as one of the document's tiles goes.
                let at = corner[0] + x as i32;
                let place = [at.div_euclid(side), y.div_euclid(side)];
                let first = at.rem_euclid(side) as usize;
                let count = (SIDE_ - first).min(SIDE_ - x);
                let to = &mut line[x..x + count];
                match self.tiles.get(&place) {
                    None => {}
                    Some(Many::All) => {
                        to.fill(u16::MAX);
                        some = true;
                    }
                    Some(Many::Some(pixels)) => {
                        let from = y.rem_euclid(side) as usize * SIDE_ + first;
                        for (to, v) in to.iter_mut().zip(&pixels[from..from + count]) {
                            *to = u16::from(*v) * 257;
                            some |= *v > 0;
                        }
                    }
                }
                x += count;
            }
        }
        some.then_some(ink)
    }

    /// Its tiles as blocks, for [`Shape::Pixels`].
    pub fn tiles(&self) -> impl Iterator<Item = ([i32; 2], Option<&[u8]>)> {
        self.tiles.iter().map(|(at, many)| match many {
            Many::All => (*at, None),
            Many::Some(pixels) => (*at, Some(&**pixels)),
        })
    }

    /// With an edge that is `by` pixels soft; it does not leave the canvas.
    pub fn softer(&self, by: f64, canvas: Area) -> Selection {
        let Some(bounds) = self.bounds() else {
            return Selection::default();
        };
        // (As far as a level of 255 can come.)
        let reach = (by * 3.0).ceil() as i32 + 1;
        let area = Area {
            from: bounds.from.map(|v| v - reach),
            to: bounds.to.map(|v| v + reach),
        };
        let [wide, high] = [0, 1].map(|i| (area.to[i] - area.from[i]) as usize);
        let kernel = bell(by);
        let mut out = vec![0.0f32; wide * high];
        let row = |(y, line): (usize, &mut [f32])| {
            let y = area.from[1] + y as i32;
            let own: Vec<f32> = (0..wide)
                .map(|x| f32::from(self.at([area.from[0] + x as i32, y])))
                .collect();
            soften(&own, &kernel, line);
        };
        out.par_chunks_exact_mut(wide).enumerate().for_each(row);
        let mut turned = turned(&out, wide);
        let mut lines = vec![0.0f32; wide * high];
        let column = |(x, line): (usize, &mut [f32])| {
            soften(&turned[x * high..(x + 1) * high], &kernel, line);
        };
        lines
            .par_chunks_exact_mut(high)
            .enumerate()
            .for_each(column);
        turned = self::turned(&lines, high);
        let level = |[x, y]: [i32; 2]| {
            let [x, y] = [x - area.from[0], y - area.from[1]];
            let there = x >= 0 && y >= 0 && (x as usize) < wide && (y as usize) < high;
            match there {
                true => (turned[y as usize * wide + x as usize] + 0.5) as u8,
                false => 0,
            }
        };
        made(area.and(canvas), &level)
    }
}

/// A bell curve whose standard deviation is `by`, from its middle to one side, all of it one.
fn bell(by: f64) -> Vec<f32> {
    let count = (by * 3.0).ceil() as usize + 1;
    let one = |i: usize| (-(i as f64 / by).powi(2) / 2.0).exp();
    let all = one(0) + 2.0 * (1..count).map(one).sum::<f64>();
    (0..count).map(|i| (one(i) / all) as f32).collect()
}

/// Outside of `from` there is nothing.
fn soften(from: &[f32], kernel: &[f32], to: &mut [f32]) {
    for (i, to) in to.iter_mut().enumerate() {
        let at = |i: Option<usize>| i.and_then(|i| from.get(i)).copied().unwrap_or(0.0);
        let sides = kernel.iter().enumerate().skip(1);
        let sides = sides.map(|(n, k)| k * (at(i.checked_sub(n)) + at(Some(i + n))));
        *to = from[i] * kernel[0] + sides.sum::<f32>();
    }
}

/// Rows of `wide` as columns.
fn turned(from: &[f32], wide: usize) -> Vec<f32> {
    let high = from.len() / wide;
    let mut out = vec![0.0; from.len()];
    let column = |(x, line): (usize, &mut [f32])| {
        let own = line.iter_mut().enumerate();
        own.for_each(|(y, v)| *v = from[y * wide + x]);
    };
    out.par_chunks_exact_mut(high).enumerate().for_each(column);
    out
}

fn whole(canvas: Area) -> Selection {
    made(canvas, &|_| 255)
}

/// The tiles in `area` by how much there is of each pixel.
fn made(area: Area, level: &(dyn Fn([i32; 2]) -> u8 + Sync)) -> Selection {
    let one = |at: [i32; 2]| {
        let mut pixels = vec![0; PIXELS];
        let corner = at.map(|v| v * i32::from(SIDE));
        for (y, line) in pixels.as_chunks_mut::<SIDE_>().0.iter_mut().enumerate() {
            let y = corner[1] + y as i32;
            if y < area.from[1] || y >= area.to[1] {
                continue;
            }
            for (x, v) in line.iter_mut().enumerate() {
                let x = corner[0] + x as i32;
                if x >= area.from[0] && x < area.to[0] {
                    *v = level([x, y]);
                }
            }
        }
        Many::of(pixels).map(|many| (at, many))
    };
    Selection {
        tiles: places(area).into_par_iter().filter_map(one).collect(),
    }
}

/// The tiles that have something of `area`.
fn places(area: Area) -> Vec<[i32; 2]> {
    let side = i32::from(SIDE);
    if (0..2).any(|i| area.from[i] >= area.to[i]) {
        return Vec::new();
    }
    let ends = |i: usize| area.from[i].div_euclid(side)..=(area.to[i] - 1).div_euclid(side);
    ends(1).flat_map(|y| ends(0).map(move |x| [x, y])).collect()
}

fn shape(
    shape: &Shape,
    hard: bool,
    canvas: Area,
    blocks: &Blocks,
) -> Result<Selection, CommandError> {
    let is_right = |all: &[f64]| all.iter().all(|v| v.is_finite() && v.abs() < 1e7);
    let area = |[left, top, right, bottom]: [f64; 4], round: fn(f64) -> f64| Area {
        from: [left.min(right), top.min(bottom)].map(|v| round(v) as i32),
        to: [left.max(right), top.max(bottom)].map(|v| round(v) as i32),
    };
    let not = || fail("a selection is made of numbers that are not too large");
    Ok(match shape {
        Shape::All => whole(canvas),
        Shape::Rectangle(ends) => {
            if !is_right(ends) {
                return Err(not());
            }
            whole(area(*ends, f64::round).and(canvas))
        }
        Shape::Ellipse(ends) => {
            if !is_right(ends) {
                return Err(not());
            }
            let [left, top, right, bottom] = *ends;
            let middle = [(left + right) / 2.0, (top + bottom) / 2.0];
            let radius = [(right - left).abs() / 2.0, (bottom - top).abs() / 2.0];
            let around = Area {
                from: area(*ends, f64::floor).from,
                to: area(*ends, f64::ceil).to,
            };
            let across = |y: f64, out: &mut Vec<f64>| {
                let part = (y - middle[1]) / radius[1];
                if radius[1] > 0.0 && part.abs() < 1.0 {
                    let by = radius[0] * (1.0 - part * part).sqrt();
                    out.extend([middle[0] - by, middle[0] + by]);
                }
            };
            filled(around.and(canvas), hard, &across)
        }
        Shape::Polygon(corners) => {
            if corners.len() < 3 || corners.len() > 1_000_000 || !is_right(corners.as_flattened()) {
                return Err(fail("a polygon has three corners or more"));
            }
            let ends = |i: usize| {
                let all = corners.iter().map(|c| c[i]);
                let least = all.clone().fold(f64::MAX, f64::min);
                [
                    least.floor() as i32,
                    all.fold(f64::MIN, f64::max).ceil() as i32,
                ]
            };
            let [[left, right], [top, bottom]] = [ends(0), ends(1)];
            let around = Area {
                from: [left, top],
                to: [right, bottom],
            };
            polygon(corners, around.and(canvas), hard)
        }
        Shape::Pixels(tiles) => {
            let format = crate::tiles::mask_format(8);
            let mut out = Selection::default();
            for tile in tiles {
                let many = match &tile.block {
                    None => Some(Many::All),
                    Some(name) => {
                        let known = name.parse::<BlockName>().ok();
                        let record = known.and_then(|name| blocks.read(name).ok());
                        let record = record.filter(|r| r.format == format);
                        let record = record.ok_or_else(|| {
                            fail(format!("there is no block {name} of 8 bits a pixel"))
                        })?;
                        Many::of(record.pixels.clone())
                    }
                };
                out.tiles.extend(many.map(|many| (tile.at, many)));
            }
            out.with(&whole(canvas), How::Intersect)
        }
    })
}

/// What is between the first and the second place where a line across meets the shape, the third
/// and the fourth and so on. `across`: where the line at a height does.
fn filled(area: Area, hard: bool, across: &(dyn Fn(f64, &mut Vec<f64>) + Sync)) -> Selection {
    let one = |at: [i32; 2]| {
        let corner = at.map(|v| v * i32::from(SIDE));
        let mut pixels = vec![0; PIXELS];
        let (mut parts, mut meets) = (vec![0.0f64; SIDE_ + 1], Vec::new());
        for (y, line) in pixels.as_chunks_mut::<SIDE_>().0.iter_mut().enumerate() {
            let y = corner[1] + y as i32;
            if y < area.from[1] || y >= area.to[1] {
                continue;
            }
            parts.fill(0.0);
            let lines = if hard { 1 } else { LINES };
            for n in 0..lines {
                meets.clear();
                across(f64::from(y) + (n as f64 + 0.5) / lines as f64, &mut meets);
                meets.sort_unstable_by(f64::total_cmp);
                for ends in meets.as_chunks::<2>().0 {
                    let [from, to] = ends.map(|v| v - f64::from(corner[0]));
                    match hard {
                        // (Those whose middle is in it.)
                        true => span(&mut parts, (from - 0.5).ceil(), (to - 0.5).ceil()),
                        false => span(&mut parts, from, to),
                    }
                }
            }
            for (x, (v, part)) in line.iter_mut().zip(&parts).enumerate() {
                let x = corner[0] + x as i32;
                if x >= area.from[0] && x < area.to[0] {
                    *v = (part / lines as f64 * 255.0 + 0.5) as u8;
                }
            }
        }
        Many::of(pixels).map(|many| (at, many))
    };
    Selection {
        tiles: places(area).into_par_iter().filter_map(one).collect(),
    }
}

/// As much more of each pixel as is between the two.
fn span(parts: &mut [f64], from: f64, to: f64) {
    let end = (parts.len() - 1) as f64;
    let (from, to) = (from.clamp(0.0, end), to.clamp(0.0, end));
    if from >= to {
        return;
    }
    let (first, last) = (from as usize, to as usize);
    if first == last {
        parts[first] += to - from;
        return;
    }
    parts[first] += (first + 1) as f64 - from;
    parts[first + 1..last].iter_mut().for_each(|v| *v += 1.0);
    parts[last] += to - last as f64;
}

fn polygon(corners: &[[f64; 2]], area: Area, hard: bool) -> Selection {
    // The edges by the rows of tiles they are in: a line looks at few of a long way round.
    let side = f64::from(SIDE);
    let mut rows: FxHashMap<i32, Vec<[[f64; 2]; 2]>> = FxHashMap::default();
    let next = corners.iter().cycle().skip(1);
    for (from, to) in corners.iter().zip(next) {
        let (top, bottom) = (from[1].min(to[1]), from[1].max(to[1]));
        if top == bottom {
            continue;
        }
        let row = |v: f64| (v / side).floor() as i32;
        let first = row(top).max(area.from[1].div_euclid(i32::from(SIDE)));
        let last = row(bottom).min(area.to[1].div_euclid(i32::from(SIDE)));
        for y in first..=last {
            rows.entry(y).or_default().push([*from, *to]);
        }
    }
    let across = |y: f64, out: &mut Vec<f64>| {
        let edges = rows.get(&((y / side).floor() as i32));
        for [from, to] in edges.into_iter().flatten() {
            if (from[1] <= y) != (to[1] <= y) {
                let part = (y - from[1]) / (to[1] - from[1]);
                out.push(from[0] + (to[0] - from[0]) * part);
            }
        }
    };
    filled(area, hard, &across)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANVAS: Area = Area {
        from: [0; 2],
        to: [600, 500],
    };

    fn of(parts: serde_json::Value) -> Selection {
        let dir = tempfile::tempdir().unwrap();
        let blocks = Blocks::new(dir.path(), None);
        let parts: Vec<Part> = serde_json::from_value(parts).unwrap();
        Selection::of(&parts, CANVAS, &blocks).unwrap()
    }

    /// How many pixels are selected, parts of them counted as such.
    fn many(selection: &Selection) -> f64 {
        let one = |(_, pixels): ([i32; 2], Option<&[u8]>)| match pixels {
            None => PIXELS as f64,
            Some(pixels) => pixels.iter().map(|v| f64::from(*v) / 255.0).sum(),
        };
        selection.tiles().map(one).sum()
    }

    #[test]
    fn a_rectangle_is_whole_pixels_and_stays_on_the_canvas() {
        let some = of(serde_json::json!([{"rectangle": [10.4, 20.6, 300.2, 400.0]}]));
        let bounds = some.bounds().unwrap();
        assert_eq!((bounds.from, bounds.to), ([10, 21], [300, 400]));
        assert_eq!(many(&some), 290.0 * 379.0);
        assert_eq!([some.at([10, 21]), some.at([9, 21])], [255, 0]);
        // Drawn from the other corner, and larger than the canvas.
        let all = of(serde_json::json!([{"rectangle": [900, 900, -50, -50]}]));
        assert_eq!(all, of(serde_json::json!([{"all": null}])));
        assert_eq!(many(&all), 600.0 * 500.0);
        assert!(all.inverse(CANVAS).is_empty());
        let rest = some.inverse(CANVAS);
        assert_eq!(many(&rest), 600.0 * 500.0 - 290.0 * 379.0);
        assert_eq!(rest.inverse(CANVAS), some);
    }

    #[test]
    fn a_circle_has_the_area_of_a_circle() {
        let area = std::f64::consts::PI * 100.0 * 150.0;
        let ends = [150.3, 60.7, 350.3, 360.7];
        for hard in [false, true] {
            let circle = of(serde_json::json!([{"ellipse": ends, "hard": hard}]));
            assert!(
                (many(&circle) / area - 1.0).abs() < 0.001,
                "{}",
                many(&circle)
            );
            let partly = |v: u8| v > 0 && v < 255;
            let mut row = (0..600).map(|x| circle.at([x, 210]));
            assert_eq!(row.any(partly), !hard);
        }
        // A polygon with as many corners is the same.
        let corners: Vec<[f64; 2]> = (0..720)
            .map(|n| f64::from(n).to_radians() / 2.0)
            .map(|a| [250.3 + 100.0 * a.cos(), 210.7 + 150.0 * a.sin()])
            .collect();
        let polygon = of(serde_json::json!([{"polygon": corners}]));
        assert!((many(&polygon) / area - 1.0).abs() < 0.001);
        let circle = of(serde_json::json!([{"ellipse": ends}]));
        let off = |x: i32, y: i32| polygon.at([x, y]).abs_diff(circle.at([x, y]));
        let most = (0..500)
            .flat_map(|y| (0..600).map(move |x| off(x, y)))
            .max();
        assert!(most.unwrap() <= 3, "{most:?}");
    }

    #[test]
    fn parts_are_added_taken_away_and_cut() {
        let two = |how: &str| {
            of(serde_json::json!([
                {"rectangle": [0, 0, 300, 300]},
                {"rectangle": [200, 200, 400, 400], "how": how},
            ]))
        };
        let square = 100.0 * 100.0;
        assert_eq!(many(&two("add")), 90_000.0 + 40_000.0 - square);
        assert_eq!(many(&two("subtract")), 90_000.0 - square);
        assert_eq!(many(&two("intersect")), square);
        // What an edge has in common with itself stays as smooth as it is.
        let circle = serde_json::json!({"ellipse": [10, 10, 200, 200]});
        let once = of(serde_json::json!([circle]));
        assert_eq!(of(serde_json::json!([circle, circle])), once);
    }

    #[test]
    fn a_soft_edge_is_half_where_the_edge_was() {
        let soft = of(serde_json::json!([{"rectangle": [200, 100, 600, 500], "feather": 10}]));
        let at = |x: i32| f64::from(soft.at([x, 300])) / 255.0;
        assert!(
            (at(199) + at(200) - 1.0).abs() < 0.02,
            "{} {}",
            at(199),
            at(200)
        );
        // (A tenth of the way from one side to the other: the bell curve's sum.)
        assert!((at(210) - 0.853).abs() < 0.02, "{}", at(210));
        assert_eq!((at(100), at(300)), (0.0, 1.0));
    }

    #[test]
    fn a_layer_that_lies_elsewhere_gets_its_own_tiles() {
        let some = of(serde_json::json!([{"ellipse": [30, 40, 330, 290]}]));
        let at = [-37, 101];
        for tile in some.places(at) {
            let Some(ink) = some.ink(tile, at) else {
                continue;
            };
            for (i, ink) in ink.iter().enumerate().step_by(97) {
                let [x, y] = [i % SIDE_, i / SIDE_].map(|v| v as i32);
                let side = i32::from(SIDE);
                let there = [tile[0] * side + x + at[0], tile[1] * side + y + at[1]];
                assert_eq!(*ink, u16::from(some.at(there)) * 257);
            }
        }
    }
}
