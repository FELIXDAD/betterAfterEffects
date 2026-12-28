//! What a stroke costs once it is done, by how large the tiles are that a layer's pixels are
//! kept in and how they are packed (docs/spec/photo-model.md): putting the paint on the layer,
//! packing the tiles it touched, and getting the ones before back.
//!
//! `cargo bench -p bae-photo --bench tiles [-- strokes|picture|project]`; the picture is made up,
//! or `BAE_BENCH_PICTURE=<file of 3840 × 2160 × RGBA bytes>`. A number is the median of 6
//! strokes.

use std::time::Instant;

use bae_model::{AuthorId, Op, PrimPath, PrimType, Stage, Value};
use rayon::prelude::*;

mod paint;
use paint::{Area, Dab, Hand, Rng, VIEW, at, cover, over, photograph, pointer, sorted_out};

const STROKES: u32 = 6;

/// A layer in tiles of `side`: RGBA of `deep` bytes a channel, not multiplied by the alpha.
struct Layer {
    side: usize,
    deep: usize,
    across: usize,
    tiles: Vec<Vec<u8>>,
}

impl Layer {
    fn new(picture: Option<&[u8]>, side: usize, deep: usize) -> Self {
        let [w, h] = VIEW.map(|v| v as usize);
        let across = w.div_ceil(side);
        let tiles = (0..across * h.div_ceil(side)).into_par_iter().map(|n| {
            let mut tile = vec![0u8; side * side * 4 * deep];
            let Some(picture) = picture else { return tile };
            let (tx, ty) = (n % across * side, n / across * side);
            for y in 0..side.min(h - ty) {
                for x in 0..side.min(w - tx) {
                    for c in 0..4 {
                        let v = picture[((ty + y) * w + tx + x) * 4 + c];
                        let to = ((y * side + x) * 4 + c) * deep;
                        // (16 bits: with something in the low ones, as a camera has.)
                        let low = if c == 3 {
                            v
                        } else {
                            (x * 7 + y * 13 + c * 29) as u8
                        };
                        match deep {
                            1 => tile[to] = v,
                            _ => tile[to..to + 2].copy_from_slice(&[low, v]),
                        }
                    }
                }
            }
            tile
        });
        Self {
            side,
            deep,
            across,
            tiles: tiles.collect(),
        }
    }

    /// The tiles that have paint in them.
    fn touched(&self, paint: &[u16], area: Area) -> Vec<usize> {
        let side = self.side as u32;
        let rows = area.from[1] / side..area.to[1].div_ceil(side);
        let columns = area.from[0] / side..area.to[0].div_ceil(side);
        let all = rows.flat_map(|y| columns.clone().map(move |x| (x, y)));
        all.filter(|(x, y)| {
            let end = ((x + 1) * side).min(VIEW[0]);
            (y * side..((y + 1) * side).min(VIEW[1])).any(|line| {
                let line = line * VIEW[0];
                paint[(line + x * side) as usize..(line + end) as usize]
                    .iter()
                    .any(|c| *c != 0)
            })
        })
        .map(|(x, y)| y as usize * self.across + x as usize)
        .collect()
    }

    /// How much of tile `n` the paint covers, in 8 bits, packed.
    fn covered(&self, n: usize, paint: &[u16]) -> Vec<u8> {
        let [w, h] = VIEW.map(|v| v as usize);
        let side = self.side;
        let (tx, ty) = (n % self.across * side, n / self.across * side);
        let mut plane = vec![0u8; side * side];
        for y in 0..side.min(h - ty) {
            for x in 0..side.min(w - tx) {
                let at = |y: usize| (paint[(ty + y) * w + tx + x] >> 8) as u8;
                let above = if y > 0 { at(y - 1) } else { 0 };
                plane[y * side + x] = at(y).wrapping_sub(above);
            }
        }
        lz4_flex::block::compress(&plane)
    }

    /// Tile `n` with the paint on it.
    fn painted(&self, n: usize, paint: &[u16], color: [f32; 3]) -> Vec<u8> {
        let [w, h] = VIEW.map(|v| v as usize);
        let (tx, ty) = (n % self.across * self.side, n / self.across * self.side);
        let mut tile = self.tiles[n].clone();
        let across = self.side.min(w - tx);
        for y in 0..self.side.min(h - ty) {
            let from = (ty + y) * w + tx;
            let paint = &paint[from..from + across];
            let line = &mut tile[y * self.side * 4 * self.deep..][..across * 4 * self.deep];
            if self.deep == 1 {
                for (p, c) in line.as_chunks_mut::<4>().0.iter_mut().zip(paint) {
                    let was = [p[0], p[1], p[2], p[3]].map(|v| f32::from(v) / 255.0);
                    let now = over(was, color, f32::from(*c) / 65535.0);
                    for (p, v) in p.iter_mut().zip(now) {
                        *p = (v * 255.0 + 0.5) as u8;
                    }
                }
            } else {
                for (p, c) in line.as_chunks_mut::<8>().0.iter_mut().zip(paint) {
                    let get = |i: usize| f32::from(u16::from_le_bytes([p[i * 2], p[i * 2 + 1]]));
                    let was = [get(0), get(1), get(2), get(3)].map(|v| v / 65535.0);
                    let now = over(was, color, f32::from(*c) / 65535.0);
                    for (p, v) in p.as_chunks_mut::<2>().0.iter_mut().zip(now) {
                        p.copy_from_slice(&((v * 65535.0 + 0.5) as u16).to_le_bytes());
                    }
                }
            }
        }
        tile
    }
}

/// [`sorted_out`] the other way.
fn put_back(from: &[u8], side: usize, deep: usize) -> Vec<u8> {
    let mut tile = vec![0u8; from.len()];
    let plane = side * side;
    let mut sums = vec![0u16; side];
    for c in 0..4 {
        sums.fill(0);
        let from = &from[c * deep * plane..][..deep * plane];
        for y in 0..side {
            let line = &mut tile[y * side * 4 * deep..][..side * 4 * deep];
            if deep == 1 {
                let from = &from[y * side..][..side];
                for ((p, s), d) in line
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(&mut sums)
                    .zip(from)
                {
                    *s = u16::from((*s as u8).wrapping_add(*d));
                    p[c] = *s as u8;
                }
            } else {
                let high = &from[y * side..][..side];
                let low = &from[plane + y * side..][..side];
                for (((p, s), h), l) in line
                    .as_chunks_mut::<8>()
                    .0
                    .iter_mut()
                    .zip(&mut sums)
                    .zip(high)
                    .zip(low)
                {
                    *s = s.wrapping_add(u16::from_le_bytes([*l, *h]));
                    p[c * 2..c * 2 + 2].copy_from_slice(&s.to_le_bytes());
                }
            }
        }
    }
    tile
}

#[derive(Clone, Copy)]
enum Packing {
    Lz4,
    Deflate,
}

impl Packing {
    fn pack(self, tile: &[u8]) -> Vec<u8> {
        match self {
            Packing::Lz4 => lz4_flex::block::compress(tile),
            Packing::Deflate => {
                let level = flate2::Compression::new(1);
                let mut to = flate2::write::ZlibEncoder::new(Vec::new(), level);
                std::io::Write::write_all(&mut to, tile).unwrap();
                to.finish().unwrap()
            }
        }
    }

    fn unpack(self, from: &[u8], size: usize) -> Vec<u8> {
        match self {
            Packing::Lz4 => lz4_flex::block::decompress(from, size).unwrap(),
            Packing::Deflate => {
                let mut out = Vec::with_capacity(size);
                let mut from = flate2::read::ZlibDecoder::new(from);
                std::io::Read::read_to_end(&mut from, &mut out).unwrap();
                out
            }
        }
    }
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1e3
}

/// A stroke of `length` pixels: its paint and where that is.
fn stroke(diameter: f32, length: f32, n: u32) -> (Vec<u16>, Area) {
    let mut paint = vec![0u16; (VIEW[0] * VIEW[1]) as usize];
    let start = n as f32 * 700.0;
    let mut hand = Hand {
        at: pointer(start, 1.0),
        left: 0.0,
        step: (diameter * 0.1).max(1.0),
        radius: diameter / 2.0,
    };
    let mut dabs: Vec<Dab> = Vec::new();
    let mut gone = 0.0;
    while gone < length {
        gone += 30.0;
        dabs.extend(hand.go(pointer(start + gone, 1.0)));
    }
    let area = Area::of(&dabs);
    cover(&mut paint, &dabs, area);
    (paint, area)
}

fn strokes(picture: &[u8]) {
    for (deep, on) in [(1, "picture"), (1, "nothing"), (2, "picture")] {
        println!("\n{} bits a channel, on {on}", deep * 8);
        for (diameter, length) in [
            (20.0, 600.0),
            (100.0, 1000.0),
            (500.0, 1500.0),
            (2000.0, 2000.0),
        ] {
            println!(" {diameter} px, {length} long");
            let all: Vec<_> = (0..STROKES).map(|n| stroke(diameter, length, n)).collect();
            for side in [128, 256, 512] {
                let layer = Layer::new((on == "picture").then_some(picture), side, deep);
                let mut count = Vec::new();
                let mut paint_ms = Vec::new();
                let mut hash_ms = Vec::new();
                let mut covers = Vec::new();
                let mut packed: Vec<[f64; 3]> = Vec::new();
                let mut packed_2: Vec<[f64; 3]> = Vec::new();
                for (paint, area) in &all {
                    let start = Instant::now();
                    let touched = layer.touched(paint, *area);
                    let new: Vec<Vec<u8>> = touched
                        .par_iter()
                        .map(|n| layer.painted(*n, paint, [0.8, 0.1, 0.1]))
                        .collect();
                    paint_ms.push(ms(start));
                    count.push(touched.len() as f64);
                    let start = Instant::now();
                    let names: Vec<_> = new.par_iter().map(|t| blake3::hash(t)).collect();
                    hash_ms.push(ms(start));
                    assert_eq!(names.len(), new.len());
                    let cover = touched.par_iter().map(|n| layer.covered(*n, paint).len());
                    covers.push(cover.sum::<usize>() as f64 / 1e6);
                    for (packing, to) in [
                        (Packing::Lz4, &mut packed),
                        (Packing::Deflate, &mut packed_2),
                    ] {
                        let start = Instant::now();
                        let small: Vec<Vec<u8>> = new
                            .par_iter()
                            .map(|t| packing.pack(&sorted_out(t, side, deep)))
                            .collect();
                        let pack = ms(start);
                        let start = Instant::now();
                        let back: Vec<Vec<u8>> = small
                            .par_iter()
                            .map(|t| {
                                put_back(&packing.unpack(t, side * side * 4 * deep), side, deep)
                            })
                            .collect();
                        let unpack = ms(start);
                        assert!(back == new, "not the same");
                        let size = small.iter().map(Vec::len).sum::<usize>() as f64 / 1e6;
                        to.push([pack, unpack, size]);
                    }
                }
                let of = |v: &[[f64; 3]], i: usize| {
                    at(&mut v.iter().map(|p| p[i]).collect::<Vec<_>>(), 0.5)
                };
                let count = at(&mut count, 0.5);
                println!(
                    "  {side:>3}: {count:>4} tiles {:>7.2} MB, painted {:>6.2} ms, hashed {:>5.2} ms, cover {:>5.2} MB | lz4 {:>6.2} MB, in {:>6.2}, out {:>6.2} ms | deflate {:>6.2} MB, in {:>6.2}, out {:>6.2} ms",
                    count * (side * side * 4 * deep) as f64 / 1e6,
                    at(&mut paint_ms, 0.5),
                    at(&mut hash_ms, 0.5),
                    at(&mut covers, 0.5),
                    of(&packed, 2),
                    of(&packed, 0),
                    of(&packed, 1),
                    of(&packed_2, 2),
                    of(&packed_2, 0),
                    of(&packed_2, 1),
                );
            }
        }
    }
}

/// A whole picture: packing, unpacking, and the next smaller size of it.
fn whole(picture: &[u8]) {
    println!("\nthe whole picture, 8.3 megapixels, all cores");
    for deep in [1, 2] {
        for side in [128, 256, 512] {
            let layer = Layer::new(Some(picture), side, deep);
            let raw = layer.tiles.iter().map(Vec::len).sum::<usize>();
            for (name, packing) in [("lz4", Packing::Lz4), ("deflate", Packing::Deflate)] {
                let mut times = [const { Vec::new() }; 2];
                let mut size = 0;
                for _ in 0..5 {
                    let start = Instant::now();
                    let small: Vec<Vec<u8>> = layer
                        .tiles
                        .par_iter()
                        .map(|t| packing.pack(&sorted_out(t, side, deep)))
                        .collect();
                    times[0].push(ms(start));
                    let start = Instant::now();
                    let back: Vec<Vec<u8>> = small
                        .par_iter()
                        .map(|t| put_back(&packing.unpack(t, side * side * 4 * deep), side, deep))
                        .collect();
                    times[1].push(ms(start));
                    assert_eq!(back.len(), small.len());
                    size = small.iter().map(Vec::len).sum::<usize>();
                }
                let speed = |t: &mut Vec<f64>| raw as f64 / 1e6 / at(t, 0.5);
                println!(
                    "  {:>2} bits, {side:>3}, {name:<7}: {:>3.0} % of {:.0} MB, in {:>5.1} GB/s, out {:>5.1} GB/s",
                    deep * 8,
                    size as f64 / raw as f64 * 100.0,
                    raw as f64 / 1e6,
                    speed(&mut times[0]),
                    speed(&mut times[1]),
                );
            }
        }
    }
}

/// What the project's own document grows by: a value of `bytes` written a thousand times.
fn project() {
    println!("\nthe project after 1000 strokes, if each writes what it changed");
    let who = AuthorId::new("user:bench").unwrap();
    for tiles in [10, 100, 1000] {
        let bytes = tiles * 20;
        let mut stage = Stage::new();
        let layer = "/layer".parse::<PrimPath>().unwrap();
        stage
            .transact(&who, "new", |tx| {
                tx.apply(Op::CreatePrim {
                    path: layer.clone(),
                    specifier: Default::default(),
                    prim_type: Some(PrimType::FOLDER),
                    index: None,
                })
            })
            .unwrap();
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let mut times = Vec::new();
        for _ in 0..1000 {
            let value: Vec<u8> = (0..bytes).map(|_| rng.next() as u8).collect();
            let start = Instant::now();
            stage
                .transact(&who, "stroke", |tx| {
                    tx.apply(Op::SetValue {
                        path: layer.clone(),
                        attr: "pixels".into(),
                        value: Some(Value::Bytes(value.into())),
                    })
                })
                .unwrap();
            times.push(ms(start));
        }
        let root = stage.sublayers().next().unwrap();
        let start = Instant::now();
        let size = root.export_snapshot().unwrap().len();
        println!(
            "  {tiles:>4} tiles a stroke: {:.2} MB, {:.0} bytes a tile, {:.3} ms a stroke, written in {:.0} ms",
            size as f64 / 1e6,
            size as f64 / 1000.0 / tiles as f64,
            at(&mut times, 0.5),
            ms(start)
        );
    }
}

fn main() {
    let only: Vec<String> = std::env::args()
        .filter(|a| !a.starts_with('-'))
        .skip(1)
        .collect();
    let all = |name: &str| only.is_empty() || only.iter().any(|a| a == name);
    println!("{} threads", rayon::current_num_threads());
    let picture = match std::env::var_os("BAE_BENCH_PICTURE") {
        Some(file) => std::fs::read(file).unwrap(),
        None => photograph(),
    };
    assert_eq!(picture.len(), (VIEW[0] * VIEW[1] * 4) as usize);
    if all("strokes") {
        strokes(&picture);
    }
    if all("picture") {
        whole(&picture);
    }
    if all("project") {
        project();
    }
}
