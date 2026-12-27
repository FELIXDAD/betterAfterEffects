//! What is selected: how much of each pixel, 0 to 255. It is in no project: whoever has selected
//! something tells the commands (`docs/spec/photo-model.md` §1).

use bae_blocks::Blocks;
use bae_model::making::fail;
use bae_model::{BlockName, CommandError};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, PoisonError, Weak};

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

/// What the parts are that somebody has made a selection of, as long as they have it.
static KNOWN: Mutex<Vec<Known>> = Mutex::new(Vec::new());
type Known = (Vec<Part>, Area, Weak<Selection>);

fn known_as(parts: &[Part], canvas: Area) -> Option<Arc<Selection>> {
    let known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let is = |(of, on, _): &&Known| *on == canvas && of == parts;
    known
        .iter()
        .rev()
        .filter(is)
        .find_map(|(.., made)| made.upgrade())
}

/// How much of each pixel of the document is selected.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    tiles: FxHashMap<[i32; 2], Many>,
}

impl Selection {
    /// `canvas`: nothing is selected outside. What somebody still has is not worked out again: a
    /// stroke is told what is selected as parts, which can take longer than the stroke.
    pub fn of(parts: &[Part], canvas: Area, blocks: &Blocks) -> Result<Arc<Self>, CommandError> {
        // (As many of the first parts as are known.)
        let known = (1..=parts.len()).rev();
        let mut known = known.filter_map(|n| Some((n, known_as(&parts[..n], canvas)?)));
        let (from, mut all) = known.next().unwrap_or_default();
        for part in &parts[from..] {
            if !(0.0..=1000.0).contains(&part.feather) {
                return Err(fail("an edge is 0 to 1000 pixels soft"));
            }
            let mut one = shape(&part.shape, part.hard, canvas, blocks)?;
            if part.feather > 0.0 {
                one = one.softer(part.feather, canvas);
            }
            all = Arc::new(match (all.is_empty(), part.how) {
                (true, How::Add) => one,
                _ => all.with(&one, part.how),
            });
        }
        if from < parts.len() {
            let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
            known.retain(|(.., made)| made.strong_count() > 0);
            known.push((parts.to_vec(), canvas, Arc::downgrade(&all)));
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
            let mut ends = [[0, SIDE_]; 2];
            if let Many::Some(pixels) = many {
                ends = [[SIDE_, 0]; 2];
                for (y, line) in pixels.as_chunks::<SIDE_>().0.iter().enumerate() {
                    let Some(first) = line.iter().position(|v| *v > 0) else {
                        continue;
                    };
                    let last = line.iter().rposition(|v| *v > 0).unwrap_or(first);
                    ends[0] = [ends[0][0].min(first), ends[0][1].max(last + 1)];
                    ends[1] = [ends[1][0].min(y), y + 1];
                }
            }
            let corner = [x * side, y * side];
            Area {
                from: [0, 1].map(|i| corner[i] + ends[i][0] as i32),
                to: [0, 1].map(|i| corner[i] + ends[i][1] as i32),
            }
        };
        self.tiles.par_iter().map(one).reduce_with(|a, b| Area {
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

    /// The same elsewhere; what leaves the canvas is gone.
    pub fn moved(&self, by: [i32; 2], canvas: Area) -> Selection {
        let from = by.map(|v| -v);
        made(self.places(from), canvas, &|at| {
            if self.is_whole(at, from) {
                return Some(Many::All);
            }
            let mut pixels = vec![0; PIXELS];
            let corner = [0, 1].map(|i| at[i] * i32::from(SIDE) + from[i]);
            self.read(corner, SIDE_, &mut pixels);
            Many::of(pixels)
        })
    }

    /// How much of the pixels from `corner` on is selected, by rows of `wide`.
    fn read(&self, corner: [i32; 2], wide: usize, to: &mut [u8]) {
        laid(corner, wide, SIDE_, to, |at| {
            Some(match self.tiles.get(&at)? {
                Many::All => Piece::All(255),
                Many::Some(pixels) => Piece::Some(pixels),
            })
        });
    }

    /// As one part, whose pixels are in the store.
    pub fn kept(&self, blocks: &Blocks) -> Part {
        let format = crate::tiles::mask_format(8);
        let one = |(at, many): (&[i32; 2], &Many)| Tile {
            at: *at,
            block: match many {
                Many::All => None,
                Many::Some(pixels) => {
                    let record = bae_blocks::Record::new(format, pixels.to_vec());
                    record.map(|record| blocks.put(record).to_string())
                }
            },
        };
        let mut tiles: Vec<Tile> = self.tiles.iter().map(one).collect();
        tiles.sort_unstable_by_key(|tile| [tile.at[1], tile.at[0]]);
        Part {
            shape: Shape::Pixels(tiles),
            how: How::Add,
            feather: 0.0,
            hard: false,
        }
    }

    /// The lines around what is selected by half or more, each closed: the corners where they
    /// turn, along the pixels.
    pub fn outline(&self) -> Vec<Vec<[i32; 2]>> {
        const WIDE: usize = SIDE_ + 2;
        let side = i32::from(SIDE);
        // To the right over a pixel, down beside it, to the left under it and up again.
        let one = |tile: &[i32; 2]| {
            let corner = tile.map(|v| v * side);
            let mut near = vec![0; WIDE * WIDE];
            self.read(corner.map(|v| v - 1), WIDE, &mut near);
            let mut out: Vec<Side> = Vec::new();
            for way in 0..4u8 {
                let [x, y] = [[0, -1], [1, 0], [0, 1], [-1, 0]][usize::from(way)];
                let down = way % 2 == 1;
                for a in 0..SIDE_ {
                    let mut from = None;
                    for b in 0..=SIDE_ {
                        let [column, row] = if down { [a, b] } else { [b, a] };
                        let at = (row + 1) * WIDE + column + 1;
                        let beside = (at as isize + y * WIDE as isize + x) as usize;
                        let edge = b < SIDE_ && near[at] >= 128 && near[beside] < 128;
                        match (edge, from) {
                            (true, None) => from = Some(b as i32),
                            (false, Some(start)) => {
                                from = None;
                                let line = a as i32 + i32::from(way == 1 || way == 2);
                                let mut ends = [start, b as i32];
                                if way > 1 {
                                    ends.reverse();
                                }
                                out.push((
                                    way,
                                    ends.map(|v| match down {
                                        true => [corner[0] + line, corner[1] + v],
                                        false => [corner[0] + v, corner[1] + line],
                                    }),
                                ));
                            }
                            _ => {}
                        }
                    }
                }
            }
            out
        };
        let edge = |at: &&[i32; 2]| {
            // (A tile that is all selected and has only such around it has no line in it.)
            let all = |at: &[i32; 2]| self.tiles.get(at) == Some(&Many::All);
            let [x, y] = **at;
            let around = [[x, y], [x - 1, y], [x + 1, y], [x, y - 1], [x, y + 1]];
            !around.iter().all(all)
        };
        let mut tiles: Vec<&[i32; 2]> = self.tiles.keys().filter(edge).collect();
        tiles.sort_unstable();
        chained(tiles.into_par_iter().flat_map_iter(one).collect())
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
        // A wide bell is made of the means of squares, and between their middles it is even: that
        // is less than a level of 255 off.
        let every = [128usize, 64, 32, 16, 8, 4, 2].into_iter();
        let every = every.clone().find(|n| by >= 6.0 * *n as f64).unwrap_or(1);
        let small = SIDE_ / every;
        // (The squares and what is between them are as soft as this by themselves.)
        let own = if every > 1 {
            (every * every) as f64 / 4.0
        } else {
            0.0
        };
        let kernel = bell((by * by - own).sqrt() / every as f64);
        let reach = kernel.len();
        let of = |(at, many): (&[i32; 2], &Many)| match many {
            Many::All => None,
            Many::Some(pixels) => Some((*at, means(pixels, every))),
        };
        let means: FxHashMap<[i32; 2], Vec<f32>> = self.tiles.par_iter().filter_map(of).collect();
        let ring = (reach * every).div_ceil(SIDE_) as i32;
        let around = move |v: i32| v - ring..=v + ring;
        let rows: FxHashSet<[i32; 2]> = self.tiles.keys().copied().collect();
        let rows: FxHashSet<[i32; 2]> = rows
            .into_iter()
            .flat_map(|[x, y]| around(x).map(move |x| [x, y]))
            .collect();
        let all: FxHashSet<[i32; 2]> = rows
            .into_iter()
            .flat_map(|[x, y]| around(y).map(move |y| [x, y]))
            .collect();
        // Of a pixel the two squares it is between, and how far it is to the second.
        let between: Vec<(usize, f32)> = (0..SIDE_)
            .map(|v| {
                let at = (v as f64 + 0.5) / every as f64 + 0.5;
                (at as usize, at.fract() as f32)
            })
            .collect();
        let one = |[x, y]: [i32; 2]| {
            let is_all = |at: [i32; 2]| self.tiles.get(&at) == Some(&Many::All);
            if around(y).all(|y| around(x).all(|x| is_all([x, y]))) {
                return Some(Many::All);
            }
            let wide = small + 2 * reach;
            let mut from = vec![0.0f32; wide * wide];
            let corner = [x, y].map(|v| v * small as i32 - reach as i32);
            laid(corner, wide, small, &mut from, |at| {
                Some(match self.tiles.get(&at)? {
                    Many::All => Piece::All(255.0),
                    Many::Some(_) => Piece::Some(means.get(&at)?),
                })
            });
            // One more on each side than there are squares in the tile.
            let some = small + 2;
            let mut across = vec![0.0f32; some * wide];
            for (from, to) in from.chunks_exact(wide).zip(across.chunks_exact_mut(some)) {
                for (n, k) in kernel.iter().enumerate() {
                    let sides = [reach - 1 - n, reach - 1 + n].map(|at| &from[at..at + some]);
                    add(to, sides, if n == 0 { k / 2.0 } else { *k });
                }
            }
            let mut soft = vec![0.0f32; some * some];
            for (y, to) in soft.chunks_exact_mut(some).enumerate() {
                for (n, k) in kernel.iter().enumerate() {
                    let sides = [reach - 1 + y - n, reach - 1 + y + n];
                    let sides = sides.map(|row| &across[row * some..(row + 1) * some]);
                    add(to, sides, if n == 0 { k / 2.0 } else { *k });
                }
            }
            if soft.iter().all(|v| *v >= 254.5) {
                return Some(Many::All);
            }
            if soft.iter().all(|v| *v < 0.5) {
                return None;
            }
            let mut pixels = vec![0u8; PIXELS];
            let mut line = vec![0.0f32; some];
            for (y, to) in pixels.as_chunks_mut::<SIDE_>().0.iter_mut().enumerate() {
                let (row, part) = between[y];
                let rows = [row, row + 1].map(|row| &soft[row * some..(row + 1) * some]);
                for (v, (a, b)) in line.iter_mut().zip(rows[0].iter().zip(rows[1])) {
                    *v = a + (b - a) * part;
                }
                for (to, (at, part)) in to.iter_mut().zip(&between) {
                    let [a, b] = [line[*at], line[at + 1]];
                    *to = (a + (b - a) * part + 0.5) as u8;
                }
            }
            Many::of(pixels)
        };
        made(all.into_iter().collect(), canvas, &one)
    }
}

/// A piece of the line around: which of four ways it goes (right, down, left, up), from where, to
/// where. What is selected is on its right.
type Side = (u8, [[i32; 2]; 2]);

/// The pieces one after the other, as closed lines.
fn chained(pieces: Vec<Side>) -> Vec<Vec<[i32; 2]>> {
    let mut next: FxHashMap<([i32; 2], u8), [i32; 2]> = pieces
        .iter()
        .map(|(way, [from, to])| ((*from, *way), *to))
        .collect();
    let mut out = Vec::new();
    for (way, [from, _]) in pieces {
        let mut line = Vec::new();
        let first = way;
        let (mut at, mut way) = (from, way);
        // (Where two pixels touch at a corner each keeps its own line: right goes first.)
        while let Some((turn, to)) = [1, 0, 3].into_iter().find_map(|turn| {
            let turn = if line.is_empty() { 0 } else { turn };
            let to = next.remove(&(at, (way + turn) % 4))?;
            Some((turn, to))
        }) {
            if turn != 0 || line.is_empty() {
                line.push(at);
            }
            way = (way + turn) % 4;
            at = to;
            // (Round. Another one may touch it here.)
            if at == from && (way + 1) % 4 == first {
                break;
            }
        }
        // (It began on the way from one corner to the next.)
        if way == first && line.len() > 4 {
            line.remove(0);
        }
        if line.len() > 3 {
            out.push(line);
        }
    }
    out
}

/// Of a tile: all of it the same, or its pixels.
enum Piece<'p, T> {
    All(T),
    Some(&'p [T]),
}

/// What is in the tiles, of `side` pixels, from the pixel `corner` on: `to` in rows of `wide`.
/// Where there is no tile it stays as it is.
fn laid<'p, T: Copy + 'p>(
    corner: [i32; 2],
    wide: usize,
    side: usize,
    to: &mut [T],
    of: impl Fn([i32; 2]) -> Option<Piece<'p, T>>,
) {
    let size = [wide, to.len() / wide].map(|v| v as i32);
    let side = side as i32;
    let ends = |i: usize| {
        let last = corner[i] + size[i] - 1;
        corner[i].div_euclid(side)..=last.div_euclid(side)
    };
    for (x, y) in ends(1).flat_map(|y| ends(0).map(move |x| (x, y))) {
        let Some(piece) = of([x, y]) else {
            continue;
        };
        let at = [x * side - corner[0], y * side - corner[1]];
        let [left, top] = at.map(|v| v.max(0));
        let [right, bottom] = [0, 1].map(|i| (at[i] + side).min(size[i]));
        for row in top..bottom {
            let to = &mut to[(row * size[0] + left) as usize..(row * size[0] + right) as usize];
            match piece {
                Piece::All(v) => to.fill(v),
                Piece::Some(all) => {
                    let from = ((row - at[1]) * side + left - at[0]) as usize;
                    to.copy_from_slice(&all[from..from + to.len()]);
                }
            }
        }
    }
}

/// The means of squares of so many pixels each way.
fn means(pixels: &[u8], every: usize) -> Vec<f32> {
    let small = SIDE_ / every;
    let mut sums = vec![0u32; small * small];
    for (y, line) in pixels.as_chunks::<SIDE_>().0.iter().enumerate() {
        let sums = &mut sums[y / every * small..][..small];
        for (sum, part) in sums.iter_mut().zip(line.chunks_exact(every)) {
            *sum += part.iter().map(|v| u32::from(*v)).sum::<u32>();
        }
    }
    let count = (every * every) as f32;
    sums.into_iter().map(|v| v as f32 / count).collect()
}

/// So much of both more.
fn add(to: &mut [f32], [a, b]: [&[f32]; 2], much: f32) {
    for (to, (a, b)) in to.iter_mut().zip(a.iter().zip(b)) {
        *to += (a + b) * much;
    }
}

/// A bell curve whose standard deviation is `by`, from its middle to one side, all of it one. (Less
/// than an eighth of a level of 255 is farther out.)
fn bell(by: f64) -> Vec<f32> {
    let count = (by * 3.5).ceil() as usize + 1;
    let one = |i: usize| (-(i as f64 / by).powi(2) / 2.0).exp();
    let all = one(0) + 2.0 * (1..count).map(one).sum::<f64>();
    (0..count).map(|i| (one(i) / all) as f32).collect()
}

fn whole(canvas: Area) -> Selection {
    made(places(canvas), canvas, &|_| Some(Many::All))
}

/// The tiles at `places`, by what `of` says there is in one; nothing is outside of `canvas`.
fn made(
    places: Vec<[i32; 2]>,
    canvas: Area,
    of: &(dyn Fn([i32; 2]) -> Option<Many> + Sync),
) -> Selection {
    let side = i32::from(SIDE);
    let one = |at: [i32; 2]| {
        let ends = |i: usize| {
            let corner = at[i] * side;
            [canvas.from[i], canvas.to[i]].map(|v| (v - corner).clamp(0, side) as usize)
        };
        let [[left, right], [top, bottom]] = [ends(0), ends(1)];
        if left >= right || top >= bottom {
            return None;
        }
        let many = of(at)?;
        if [left, top, right, bottom] == [0, 0, SIDE_, SIDE_] {
            return Some((at, many));
        }
        let mut pixels = many.pixels();
        for (y, line) in pixels.as_chunks_mut::<SIDE_>().0.iter_mut().enumerate() {
            match (top..bottom).contains(&y) {
                true => {
                    line[..left].fill(0);
                    line[right..].fill(0);
                }
                false => line.fill(0),
            }
        }
        Many::of(pixels).map(|many| (at, many))
    };
    Selection {
        tiles: places.into_par_iter().filter_map(one).collect(),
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
            filled(around.and(canvas), hard, &|lines, out| {
                for n in lines.all() {
                    let part = (lines.at(n) - middle[1]) / radius[1];
                    if radius[1] > 0.0 && part.abs() < 1.0 {
                        let by = radius[0] * (1.0 - part * part).sqrt();
                        out.extend([(n, middle[0] - by), (n, middle[0] + by)]);
                    }
                }
            })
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

/// Where lines across meet a shape, each with its number.
type Meets = Vec<(usize, f64)>;

/// The lines across a row of tiles that are looked at: so many to a pixel, evenly.
struct Lines {
    /// Where the row begins.
    top: f64,
    to_a_pixel: usize,
}

impl Lines {
    fn all(&self) -> std::ops::Range<usize> {
        0..SIDE_ * self.to_a_pixel
    }

    fn at(&self, n: usize) -> f64 {
        self.top + (n as f64 + 0.5) / self.to_a_pixel as f64
    }

    /// Those that can be between two heights.
    fn between(&self, top: f64, bottom: f64) -> std::ops::Range<usize> {
        let n = |v: f64| (v - self.top) * self.to_a_pixel as f64;
        let end = self.all().end;
        // (One more on each side: whoever asks looks at what `at` says.)
        let from = (n(top) - 2.0).clamp(0.0, end as f64) as usize;
        from..((n(bottom) + 2.0).clamp(0.0, end as f64) as usize)
    }
}

/// A tile while its rows are made, from the top.
#[derive(Default)]
struct Rows {
    /// Nothing until a row is not all the same as those before.
    pixels: Vec<u8>,
    same: u8,
}

impl Rows {
    fn row(&mut self, y: usize) -> &mut [u8] {
        if self.pixels.is_empty() {
            self.pixels = vec![0; PIXELS];
            self.pixels[..y * SIDE_].fill(self.same);
        }
        &mut self.pixels[y * SIDE_..(y + 1) * SIDE_]
    }

    fn all(&mut self, y: usize, v: u8) {
        if self.pixels.is_empty() && (y == 0 || v == self.same) {
            self.same = v;
        } else {
            self.row(y).fill(v);
        }
    }

    fn many(self) -> Option<Many> {
        match (self.pixels.is_empty(), self.same) {
            (true, 0) => None,
            (true, 255) => Some(Many::All),
            (true, v) => Many::of(vec![v; PIXELS]),
            (false, _) => Many::of(self.pixels),
        }
    }
}

/// What is between the first and the second place where a line across meets the shape, the third
/// and the fourth and so on. `meets`: where the lines across a row of tiles do.
fn filled(area: Area, hard: bool, meets: &(dyn Fn(&Lines, &mut Meets) + Sync)) -> Selection {
    if (0..2).any(|i| area.from[i] >= area.to[i]) {
        return Selection::default();
    }
    let side = i32::from(SIDE);
    let ends = |i: usize| area.from[i].div_euclid(side)..=(area.to[i] - 1).div_euclid(side);
    let to_a_pixel = if hard { 1 } else { LINES };
    let (first, count) = (*ends(0).start(), ends(0).count());
    let left = f64::from(first * side);
    let [from, to] = [area.from[0], area.to[0]].map(|v| f64::from(v) - left);
    let one = |tile: i32| -> Vec<([i32; 2], Many)> {
        let top = tile * side;
        let lines = Lines {
            top: f64::from(top),
            to_a_pixel,
        };
        let mut all = Meets::new();
        meets(&lines, &mut all);
        all.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let mut rest = &all[..];
        let mut tiles: Vec<Rows> = (0..count).map(|_| Rows::default()).collect();
        // How much more of each pixel there is than of the one before it, and the tiles that have
        // such a change in this row.
        let mut more = vec![0.0f64; count * SIDE_ + 2];
        let mut changes = vec![false; count + 1];
        for y in 0..SIDE_ {
            let (own, next) = rest.split_at(rest.partition_point(|m| m.0 < (y + 1) * to_a_pixel));
            rest = next;
            let in_area = (area.from[1]..area.to[1]).contains(&(top + y as i32));
            for line in own.chunk_by(|a, b| a.0 == b.0).filter(|_| in_area) {
                for [a, b] in line.as_chunks::<2>().0 {
                    let ends = [a.1, b.1].map(|v| match hard {
                        // (Those whose middle is in it.)
                        true => (v - left - 0.5).ceil().clamp(from, to),
                        false => (v - left).clamp(from, to),
                    });
                    for (at, sign) in ends.into_iter().zip([1.0, -1.0]) {
                        let (pixel, part) = (at as usize, at.fract());
                        more[pixel] += sign * (1.0 - part);
                        more[pixel + 1] += sign * part;
                        changes[pixel / SIDE_] = true;
                        changes[(pixel + 1) / SIDE_] = true;
                    }
                }
            }
            let level = |v: f64| (v / to_a_pixel as f64 * 255.0 + 0.5) as u8;
            let mut now = 0.0;
            for (n, tile) in tiles.iter_mut().enumerate() {
                if !std::mem::take(&mut changes[n]) {
                    tile.all(y, level(now));
                    continue;
                }
                let more = &mut more[n * SIDE_..(n + 1) * SIDE_];
                for (v, more) in tile.row(y).iter_mut().zip(more) {
                    now += std::mem::take(more);
                    *v = level(now);
                }
            }
            changes[count] = false;
            more[count * SIDE_..].fill(0.0);
        }
        let tiles = tiles.into_iter().zip(first..);
        tiles
            .filter_map(|(rows, x)| Some(([x, tile], rows.many()?)))
            .collect()
    };
    let rows: Vec<i32> = ends(1).collect();
    Selection {
        tiles: rows.into_par_iter().flat_map_iter(one).collect(),
    }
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
    filled(area, hard, &|lines, out| {
        let edges = rows.get(&((lines.top / side) as i32));
        for [from, to] in edges.into_iter().flatten() {
            for n in lines.between(from[1].min(to[1]), from[1].max(to[1])) {
                let y = lines.at(n);
                if (from[1] <= y) != (to[1] <= y) {
                    let part = (y - from[1]) / (to[1] - from[1]);
                    out.push((n, from[0] + (to[0] - from[0]) * part));
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANVAS: Area = Area {
        from: [0; 2],
        to: [600, 500],
    };

    fn of(parts: serde_json::Value) -> Arc<Selection> {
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
        assert_eq!(rest.inverse(CANVAS), *some);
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
    fn the_line_goes_all_around() {
        let some = of(serde_json::json!([{"rectangle": [100, 100, 400, 300]}]));
        let length = |all: &[Vec<[i32; 2]>]| -> i32 {
            let one = |line: &Vec<[i32; 2]>| -> i32 {
                let next = line.iter().cycle().skip(1);
                let far =
                    |(a, b): (&[i32; 2], &[i32; 2])| (a[0] - b[0]).abs() + (a[1] - b[1]).abs();
                line.iter().zip(next).map(far).sum()
            };
            all.iter().map(one).sum()
        };
        // (Its corners and no others, though it goes through four tiles.)
        assert_eq!(some.outline().iter().map(Vec::len).collect::<Vec<_>>(), [4]);
        assert_eq!(length(&some.outline()), 2 * (300 + 200));
        let hole = of(serde_json::json!([{"rectangle": [100, 100, 400, 300]},
            {"rectangle": [200, 150, 220, 170], "how": "subtract"}]));
        assert_eq!(length(&hole.outline()), 2 * (300 + 200) + 80);
        // Two that touch at a corner have a line each.
        let two = of(
            serde_json::json!([{"rectangle": [10, 10, 20, 20]}, {"rectangle": [20, 20, 30, 30]}]),
        );
        assert_eq!(
            two.outline().iter().map(Vec::len).collect::<Vec<_>>(),
            [4, 4]
        );
        // (The way round the first begins to the right of the second.)
        let two = of(serde_json::json!([{"rectangle": [250, 100, 260, 200]},
            {"rectangle": [257, 50, 300, 100]}, {"rectangle": [260, 200, 280, 220]}]));
        assert_eq!(two.outline().iter().map(Vec::len).max(), Some(8));
        // To the edge of the canvas and beyond; and one that was moved.
        let moved = some.moved([-150, 0], CANVAS);
        let bounds = moved.bounds().unwrap();
        assert_eq!((bounds.from, bounds.to), ([0, 100], [250, 300]));
        assert_eq!(length(&moved.outline()), 2 * (250 + 200));
    }

    #[test]
    fn what_is_kept_as_pixels_is_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let blocks = Blocks::new(dir.path(), None);
        let some = of(serde_json::json!([{"ellipse": [30, 40, 530, 390], "feather": 4}]));
        let again = Selection::of(&[some.kept(&blocks)], CANVAS, &blocks).unwrap();
        assert_eq!(again, some);
    }

    #[test]
    fn what_somebody_has_is_not_worked_out_again() {
        let part = serde_json::json!({"ellipse": [31, 41, 531, 391], "feather": 5});
        let first = of(serde_json::json!([part]));
        assert!(Arc::ptr_eq(&first, &of(serde_json::json!([part]))));
        // Another canvas is another selection, and so are more parts; which begin with this one.
        let (dir, smaller) = (
            tempfile::tempdir().unwrap(),
            Area {
                to: [300, 300],
                ..CANVAS
            },
        );
        let parts = serde_json::from_value::<Vec<Part>>(serde_json::json!([part])).unwrap();
        let other = Selection::of(&parts, smaller, &Blocks::new(dir.path(), None)).unwrap();
        assert_eq!(other.at([400, 200]), 0);
        let hole = serde_json::json!({"rectangle": [200, 200, 220, 220], "how": "subtract"});
        let more = of(serde_json::json!([part, hole]));
        assert_eq!([first.at([210, 210]), more.at([210, 210])], [255, 0]);
        assert_eq!(more.at([300, 300]), first.at([300, 300]));
    }

    /// Every pixel by itself, as the bell curve says.
    fn soft(from: &Selection, by: f64) -> impl Fn([i32; 2]) -> f64 {
        let kernel = bell(by);
        let [wide, high] = CANVAS.to.map(|v| v as usize);
        let side = move |n: usize, at: &dyn Fn(i32) -> f64| -> f64 {
            let both = |(i, k): (usize, &f32)| match i as i32 {
                0 => f64::from(*k) * at(n as i32),
                i => f64::from(*k) * (at(n as i32 - i) + at(n as i32 + i)),
            };
            kernel.iter().enumerate().map(both).sum()
        };
        let mut across = vec![0.0; wide * high];
        for (i, v) in across.iter_mut().enumerate() {
            let row = (i / wide) as i32;
            *v = side(i % wide, &|x| f64::from(from.at([x, row])));
        }
        move |[x, y]| {
            let there = |y: i32| (0..high as i32).contains(&y);
            side(y as usize, &|y| match there(y) {
                true => across[y as usize * wide + x as usize],
                false => 0.0,
            })
        }
    }

    #[test]
    fn a_soft_edge_is_that_of_the_bell_curve() {
        let shape = serde_json::json!({"ellipse": [120, 90, 480, 410]});
        let hard = of(serde_json::json!([shape]));
        for by in [0.4, 5.0, 12.0, 37.0, 100.0] {
            let mut own = shape.clone();
            own["feather"] = by.into();
            let some = of(serde_json::json!([own]));
            let right = soft(&hard, by);
            let mut most = 0.0f64;
            for y in (0..500).step_by(7) {
                for x in (0..600).step_by(3) {
                    most = most.max((f64::from(some.at([x, y])) - right([x, y])).abs());
                }
            }
            // (Half a level is what whole numbers cost.)
            assert!(most < 1.0, "{by}: {most}");
        }
    }

    /// `cargo test --release -p bae-photo how_long -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement"]
    fn how_long_it_takes_on_a_large_canvas() {
        let canvas = Area {
            from: [0; 2],
            to: [8000; 2],
        };
        // Round the canvas in steps of two pixels that jump about, as a magnetic edge does.
        let mut seed = 1u32;
        let mut jump = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(seed >> 16) / 65536.0 * 12.0 - 6.0
        };
        let ragged: Vec<[f64; 2]> = (0..11_000)
            .map(|n| (f64::from(n) / 11_000.0 * std::f64::consts::TAU).sin_cos())
            .map(|(sin, cos)| {
                [
                    4000.0 + 3500.0 * cos + jump(),
                    4000.0 + 3500.0 * sin + jump(),
                ]
            })
            .collect();
        let round = serde_json::json!({"ellipse": [200, 200, 7800, 7800]});
        let (mut soft, mut wide) = (round.clone(), round.clone());
        (soft["feather"], wide["feather"]) = (5.into(), 100.into());
        let dir = tempfile::tempdir().unwrap();
        let blocks = Blocks::new(dir.path(), None);
        for (name, part) in [
            ("an ellipse", round),
            ("feather 5", soft),
            ("feather 100", wide),
            ("a ragged lasso", serde_json::json!({"polygon": ragged})),
        ] {
            let parts: Vec<Part> = serde_json::from_value(serde_json::json!([part])).unwrap();
            let mut all = Vec::new();
            for _ in 0..3 {
                let start = std::time::Instant::now();
                let made = Selection::of(&parts, canvas, &blocks).unwrap();
                let first = start.elapsed();
                let line = made.outline().len();
                all.push((first.as_millis(), start.elapsed().as_millis(), line));
            }
            println!("TIME {name}: selected, with its line (ms), pieces of it: {all:?}");
        }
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
