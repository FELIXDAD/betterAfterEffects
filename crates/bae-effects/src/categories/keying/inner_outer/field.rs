//! What Inner/Outer Key gets from the paths alone: which pixels are certain, from which
//! certain pixel each other one takes its two colours, and the clean-up strokes. As After
//! Effects 26.2.1 finds it (measured with 119 settings).

use bae_model::{BezierPath, drawable};
use bae_render::mask::{polygons, to_bez_path};
use glam::DVec2;
use kurbo::Affine;

/// Certainly foreground, certainly background (paths that cross make both); or the edge is
/// somewhere there.
const INSIDE: u8 = 1;
const OUTSIDE: u8 = 2;
pub(super) const OPEN: u8 = 4;
/// So much of a pixel is covered by a path that holds it, found with so many lines.
const HELD: f32 = 0.4458;
const LINES: usize = 16;
/// How far the colours are blurred, and so read beside an uncertain pixel.
pub(super) const BLUR: i32 = 3;
/// The sweeps leave out the outermost pixels of the layer: those keep their own colour.
const MARGIN: usize = 2;
/// A step to the side and one across a corner: 1 and 1.4 pixels.
const SIDE: u64 = 5;
const CORNER: u64 = 7;
/// Set beside a place, whose 15 bits hold any layer: in the foreground's x that the pixel is
/// certainly inside, in the background's x that it is certainly outside.
const MARK: u32 = 1 << 15;

/// A part of the layer's pixels: from `min`, so many.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Area {
    pub min: [usize; 2],
    pub size: [usize; 2],
}

/// A mask's path in the layer's pixels.
#[derive(Clone, Debug)]
pub(super) struct Outline {
    /// Its segments, each in pieces fine enough to tell the way along it.
    segments: Vec<Vec<DVec2>>,
    /// The corners of what it holds, as After Effects draws masks.
    corners: Vec<DVec2>,
}

impl Outline {
    /// `at` turns layer coordinates into pixels: times the first, less the second.
    pub fn new(shape: &BezierPath, (scale, corner): (f64, DVec2)) -> Option<Self> {
        let count = shape.vertices.len();
        if count < 2 || !shape.is_consistent() {
            return None;
        }
        let vertex = |i: usize| DVec2::from_array(shape.vertices[i].map(drawable)) * scale - corner;
        let tangent = |t: [f64; 2]| DVec2::from_array(t.map(drawable)) * scale;
        let segments = (0..if shape.closed { count } else { count - 1 }).map(|i| {
            let next = (i + 1) % count;
            let (a, d) = (vertex(i), vertex(next));
            let (out, into) = (
                tangent(shape.out_tangents[i]),
                tangent(shape.in_tangents[next]),
            );
            if out == DVec2::ZERO && into == DVec2::ZERO {
                return vec![a, d];
            }
            let (b, c) = (a + out, d + into);
            let long = a.distance(b) + b.distance(c) + c.distance(d);
            // (Where the brush is set down goes by the way along it.)
            let pieces = (long * 4.0).clamp(32.0, 4096.0).ceil();
            (0..=pieces as usize)
                .map(|k| {
                    let t = k as f64 / pieces;
                    let u = 1.0 - t;
                    a * u.powi(3) + b * (3.0 * u * u * t) + c * (3.0 * u * t * t) + d * t.powi(3)
                })
                .collect()
        });
        let segments: Vec<_> = segments.collect();
        let pixels = Affine::translate((-corner.x, -corner.y)) * Affine::scale(scale);
        let corners = polygons(&(pixels * to_bez_path(shape)), 1.0);
        Some(Self {
            segments,
            corners: (corners.iter().flatten())
                .map(|p| DVec2::new(p.x, p.y))
                .collect(),
        })
    }

    /// The pixels a brush goes over that is set down every `step` pixels, anew from each
    /// vertex, if it touches the layer of `size` with its `reach`.
    fn dabs(&self, step: f64, reach: i32, size: [usize; 2]) -> Vec<[i32; 2]> {
        let near = |v: f64, long: usize| {
            (v + f64::from(reach) >= 0.0) && v - f64::from(reach) <= long as f64
        };
        let mut out = Vec::new();
        for segment in &self.segments {
            let mut left = 0.0;
            for pair in segment.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let long = a.distance(b);
                // (A vertex far outside: only what is near the layer.)
                while left < long {
                    let p = a.lerp(b, left / long);
                    if near(p.x, size[0]) && near(p.y, size[1]) {
                        out.push([p.x, p.y].map(|v| (v + 1e-9).floor() as i32));
                        left += step;
                    } else {
                        left += step * ((away(p, size) - f64::from(reach)) / step).floor().max(1.0);
                    }
                }
                left -= long;
            }
        }
        out
    }
}

/// How far `p` is from the layer.
fn away(p: DVec2, size: [usize; 2]) -> f64 {
    let far = DVec2::new(size[0] as f64, size[1] as f64);
    p.distance(p.clamp(DVec2::ZERO, far))
}

/// Which pixels `paths` hold, by row: where that changes, in order. A second path within the
/// first takes its own out again.
fn held(paths: &[Outline], [w, h]: [usize; 2]) -> Vec<Vec<usize>> {
    let mut out = vec![Vec::new(); h];
    let mut crossings: Vec<(u32, f32)> = Vec::new();
    let mut cover: Vec<(usize, f32)> = Vec::new();
    for path in paths {
        // Where the lines cross it, by line.
        crossings.clear();
        let mut cross = |a: DVec2, b: DVec2| {
            let line = |y: f64| {
                (y * LINES as f64 - 0.5)
                    .ceil()
                    .clamp(0.0, (h * LINES) as f64) as u32
            };
            let slope = (b.x - a.x) / (b.y - a.y);
            for at in line(a.y.min(b.y))..line(a.y.max(b.y)) {
                let y = (f64::from(at) + 0.5) / LINES as f64;
                crossings.push((at, (a.x + (y - a.y) * slope).clamp(0.0, w as f64) as f32));
            }
        };
        for (a, b) in path.corners.iter().zip(path.corners.iter().cycle().skip(1)) {
            cross(*a, *b);
        }
        crossings.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        for lines in crossings.chunk_by(|a, b| a.0 as usize / LINES == b.0 as usize / LINES) {
            // How much more of a pixel is covered than of the one before it.
            cover.clear();
            for pair in lines
                .chunk_by(|a, b| a.0 == b.0)
                .flat_map(|line| line.as_chunks::<2>().0)
            {
                for (x, sign) in [(pair[0].1, 1.0), (pair[1].1, -1.0)] {
                    let part = x.fract();
                    cover.push((x as usize, sign * (1.0 - part)));
                    cover.push((x as usize + 1, sign * part));
                }
            }
            cover.sort_unstable_by_key(|c| c.0);
            let changes = &mut out[lines[0].0 as usize / LINES];
            let (mut covered, mut inside) = (0.0, false);
            for same in cover.chunk_by(|a, b| a.0 == b.0) {
                covered += same.iter().map(|c| c.1).sum::<f32>();
                if (covered >= HELD * LINES as f32) != inside && same[0].0 < w {
                    inside = !inside;
                    changes.push(same[0].0);
                }
            }
            if inside {
                changes.push(w);
            }
        }
    }
    for changes in &mut out {
        changes.sort_unstable();
    }
    out
}

/// Where the edge may be, and what tells where its pixels take their colours.
pub(super) struct Field {
    /// The layer's.
    pub size: [usize; 2],
    /// The pixels [`Self::places`] has; the nearest of them says what one beside them is.
    pub area: Area,
    /// What each pixel of the layer is.
    pub kinds: Vec<u8>,
    /// By square of `area`, for the foreground and for the background ([`needed`]).
    pub needed: [Vec<bool>; 2],
}

impl Field {
    /// For a layer of `size`. With a `radius` all paths are on one side, and the edge is as
    /// near to them. `None`: there is nothing to find out, or nothing to find it from.
    pub fn new(
        size: [usize; 2],
        inside: &[Outline],
        outside: &[Outline],
        radius: Option<f64>,
    ) -> Option<Self> {
        let [w, h] = size;
        if size.contains(&0) || size.iter().any(|&v| v >= MARK as usize) {
            return None;
        }
        let one_side = if inside.is_empty() { outside } else { inside };
        let (inside, outside) = match radius {
            Some(_) => (held(one_side, size), None),
            None => (held(inside, size), Some(held(outside, size))),
        };
        let mut kinds = vec![OPEN; w * h];
        let mut found = 0;
        for (y, row) in kinds.chunks_exact_mut(w).enumerate() {
            let (inside, outside) = (&inside[y], outside.as_ref().map_or(&inside[y], |o| &o[y]));
            let (mut at, mut i, mut o) = (0, 0, 0);
            while at < w {
                let next = |changes: &[usize], n: usize| changes.get(n).copied().unwrap_or(w);
                let to = next(inside, i).min(next(outside, o)).min(w);
                let kind = match (i % 2 == 1, o % 2 == 1) {
                    (true, held) => INSIDE | if held { 0 } else { OUTSIDE },
                    (false, false) => OUTSIDE,
                    (false, true) => OPEN,
                };
                if at < to {
                    row[at..to].fill(kind);
                    found |= kind;
                }
                at = to;
                while i < inside.len() && inside[i] <= at {
                    i += 1;
                }
                while o < outside.len() && outside[o] <= at {
                    o += 1;
                }
            }
        }
        if let Some(radius) = radius {
            for path in one_side {
                open(&mut kinds, size, path, radius);
            }
            found = kinds
                .chunks_exact(w)
                .fold(0, |all, row| all | presence(row));
        }
        if found != INSIDE | OUTSIDE | OPEN {
            return None;
        }
        let area = changing(&kinds, size);
        let of = |kind| needed(&kinds, size, area, kind);
        let (fore, back) = both(|| of(INSIDE), || of(OUTSIDE));
        Some(Self {
            size,
            area,
            kinds,
            needed: [fore, back],
        })
    }

    /// Of each pixel of `area` four numbers of 16 bits: where on the layer its foreground's
    /// colour is, x and y, and its background's, with [`MARK`]s. (`nearest.rs` finds them on
    /// the GPU; this is for a layer too large for that.)
    pub fn places(&self) -> Vec<u8> {
        let Self {
            size,
            area,
            ref kinds,
            ref needed,
        } = *self;
        let w = size[0];
        let of = |kind, needed: &[bool]| nearest(kinds, size, area, kind, needed);
        let [aw, ah] = area.size;
        let (fore, back) = both(|| of(INSIDE, &needed[0]), || of(OUTSIDE, &needed[1]));
        let mut places = vec![0_u8; aw * ah * 8];
        // (Rows by themselves: in as many parts as pay.)
        let part = ah.div_ceil(4);
        std::thread::scope(|scope| {
            for (n, places) in places.chunks_mut(part * aw * 8).enumerate() {
                let (fore, back) = (&fore, &back);
                scope.spawn(move || {
                    for (y, places) in (n * part..).zip(places.chunks_exact_mut(aw * 8)) {
                        let kinds = &kinds[(area.min[1] + y) * w + area.min[0]..][..aw];
                        let from = (y + 1) * (aw + 2) + 1;
                        let (fore, back) = (&fore[from..][..aw], &back[from..][..aw]);
                        let both = kinds.iter().zip(fore.iter().zip(back));
                        for (place, (kind, (fore, back))) in
                            places.as_chunks_mut::<8>().0.iter_mut().zip(both)
                        {
                            let inside = u32::from(kind & INSIDE) * MARK;
                            let outside = u32::from(kind & OUTSIDE) / 2 * MARK;
                            let place_of = u64::from(*fore as u32 | inside)
                                | u64::from(*back as u32 | outside) << 32;
                            *place = place_of.to_le_bytes();
                        }
                    }
                });
            }
        });
        places
    }
}

/// The results of two jobs, done at the same time.
fn both<A: Send, B: Send>(a: impl FnOnce() -> A + Send, b: impl FnOnce() -> B) -> (A, B) {
    std::thread::scope(|scope| {
        let a = scope.spawn(a);
        let b = b();
        (a.join().unwrap(), b)
    })
}

/// Takes out of `kinds` what a round brush of `radius` along `path` goes over.
fn open(kinds: &mut [u8], [w, h]: [usize; 2], path: &Outline, radius: f64) {
    let radius = radius.round().max(1.0);
    let reach = radius as i32 - 1;
    // How far the brush goes to each side, by row.
    let rows: Vec<i32> = (-reach..=reach)
        .map(|y| {
            let left = radius * radius - f64::from(y * y);
            (left.sqrt().ceil() as i32 - 1).max(0)
        })
        .collect();
    let mut last = None;
    for [x, y] in path.dabs(radius / 3.0, reach, [w, h]) {
        if last.replace([x, y]) == Some([x, y]) {
            continue;
        }
        for (dy, wide) in (-reach..=reach).zip(&rows) {
            let (row, from, to) = (y + dy, (x - wide).max(0), (x + wide + 1).min(w as i32));
            if (0..h as i32).contains(&row) && from < to {
                let at = row as usize * w;
                kinds[at + from as usize..at + to as usize].fill(OPEN);
            }
        }
    }
}

/// The uncertain pixels and those where `kinds` change, with what is read beside them.
fn changing(kinds: &[u8], [w, h]: [usize; 2]) -> Area {
    let (mut min, mut max) = ([w, h], [0; 2]);
    let mut above = &kinds[..w];
    for (y, row) in kinds.chunks_exact(w).enumerate() {
        // (All one and as above, as two comparisons of memory.)
        if row[0] == OPEN || row[1..] != row[..w - 1] || row != above {
            let edge = |x: &usize| {
                let kind = row[*x];
                kind == OPEN || kind != above[*x] || *x > 0 && kind != row[*x - 1]
            };
            // Only what makes the area larger.
            if let Some(x) = (0..min[0].min(w - 1) + 1).find(edge) {
                min[0] = min[0].min(x.max(1) - 1);
            }
            if let Some(x) = (max[0].max(1) - 1..w).rfind(edge) {
                max[0] = max[0].max(x + 1);
            }
            min[1] = min[1].min(y.max(1) - 1);
            max[1] = y + 1;
        }
        above = row;
    }
    let pad = BLUR as usize + 1;
    let min = min.map(|v| v.saturating_sub(pad));
    Area {
        min,
        size: [
            (max[0] + pad).min(w) - min[0],
            (max[1] + pad).min(h) - min[1],
        ],
    }
}

/// All the kinds there are in `row`.
fn presence(row: &[u8]) -> u8 {
    let (words, rest) = row.as_chunks::<16>();
    let all = words
        .iter()
        .fold(0, |all, word| all | u128::from_le_bytes(*word));
    (all.to_le_bytes().iter())
        .chain(rest)
        .fold(0, |all, kind| all | kind)
}

/// The side of the squares that are looked at as one ([`needed`]).
pub(super) const SQUARE: usize = 16;

/// Which squares of `area` the sweeps for `kind` need. In those deep in the other side's
/// certain pixels, no way passes that an uncertain pixel's colour comes by: it would be longer
/// than the longest there can be.
fn needed(kinds: &[u8], [w, h]: [usize; 2], area: Area, kind: u8) -> Vec<bool> {
    let [wide, high] = area.size.map(|v| v.div_ceil(SQUARE));
    let at = |x: usize, y: usize| y * wide + x;
    // What is in each square; and whether a way can end there (none leads along the layer's
    // outermost pixels).
    let mut all = vec![0_u8; wide * high];
    let mut ends = vec![false; wide * high];
    for y in area.min[1]..area.min[1] + area.size[1] {
        let row = &kinds[y * w + area.min[0]..][..area.size[0]];
        let outermost = y == 0 || y + 1 == h;
        for (x, pixels) in row.chunks(SQUARE).enumerate() {
            let at = at(x, (y - area.min[1]) / SQUARE);
            let there = presence(pixels);
            all[at] |= there;
            if there & kind != 0 && !ends[at] && !outermost {
                let left = area.min[0] + x * SQUARE;
                let mut inner = (left..).zip(pixels).filter(|(x, _)| *x > 0 && x + 1 < w);
                ends[at] = inner.any(|(_, k)| k & kind != 0);
            }
        }
    }
    // How many squares away the nearest of `from` is.
    let away = |from: &dyn Fn(usize) -> bool| {
        const FAR: usize = usize::MAX / 2;
        let mut far: Vec<_> = (0..wide * high)
            .map(|i| if from(i) { 0 } else { FAR })
            .collect();
        for down in [true, false] {
            for n in 0..wide * high {
                let i = if down { n } else { wide * high - 1 - n };
                let (x, y) = (i % wide, i / wide);
                let mut best = far[i];
                for by in y.max(1) - 1..(y + 2).min(high) {
                    for bx in x.max(1) - 1..(x + 2).min(wide) {
                        best = best.min(far[at(bx, by)] + 1);
                    }
                }
                far[i] = best;
            }
        }
        far
    };
    let open = away(&|i| all[i] & OPEN != 0);
    let end = away(&|i| ends[i]);
    // The longest way of an uncertain pixel, or one close to it, in steps of the sweeps.
    let longest = (0..all.len())
        .filter(|i| open[*i] <= 1)
        .map(|i| end[i])
        .max()
        .unwrap_or(0);
    let longest = longest
        .saturating_add(1)
        .saturating_mul(SQUARE * CORNER as usize);
    let close = away(&|i| all[i] & (OPEN | kind) != 0);
    let other = away(&|i| all[i] != kind);
    (0..all.len())
        .map(|i| {
            if all[i] == kind {
                return other[i] <= 1;
            }
            // In and out again, but for the three pixels an uncertain one reads beside it.
            let inside = (close[i].max(1) - 1) * SQUARE * SIDE as usize;
            close[i] == 0
                || 2 * inside <= longest.saturating_add(BLUR as usize * 2 * CORNER as usize)
        })
        .collect()
}

/// For each pixel of `area`, with a border of one, the pixel of `kind` that two sweeps bring
/// there, x in the lowest 16 bits and y in the next, where it is of use ([`needed`]). Each
/// takes over its neighbour's if that makes its way shorter, first from above, then from below.
///
/// A way is one number with its place: the length above, then which neighbour it came by, so
/// that the smallest is the shortest and of equal ones the first asked.
fn nearest(kinds: &[u8], size: [usize; 2], area: Area, kind: u8, needed: &[bool]) -> Vec<u64> {
    const LENGTH: u32 = 35;
    const BY: u64 = 1 << 32;
    const WITHOUT_BY: u64 = !(7 * BY);
    const FAR: u64 = 1 << 60;
    let step = |length: u64, by: u64| (length << LENGTH) + by * BY;
    let [w, h] = size;
    let [aw, ah] = area.size;
    let wide = aw + 2;
    // Of a row the parts that are needed, from the border's pixel on.
    let parts: Vec<Vec<std::ops::Range<usize>>> = (needed.chunks_exact(aw.div_ceil(SQUARE)))
        .map(|squares| {
            let mut from = 0;
            let mut parts = Vec::new();
            for same in squares.chunk_by(|a, b| a == b) {
                let to = from + same.len();
                if same[0] {
                    parts.push(from * SQUARE + 1..(to * SQUARE).min(aw) + 1);
                }
                from = to;
            }
            parts
        })
        .collect();
    let swept = |min: usize, size: usize, long: usize| {
        let from = min.max(MARGIN);
        from - min..(min + size).min(long.saturating_sub(MARGIN)).max(from) - min
    };
    let rows = swept(area.min[1], ah, h);
    let columns = swept(area.min[0], aw, w);
    let mut ways = vec![0_u64; wide * (ah + 2)];
    // Nothing comes from what is not needed: what is beside the parts, and the rows where
    // others begin.
    for (y, row) in ways.chunks_exact_mut(wide).enumerate() {
        let square = y.max(1) - 1;
        if y == 0 || y > ah || square % SQUARE == 0 || square % SQUARE == SQUARE - 1 {
            row.fill(FAR);
        } else {
            for part in &parts[square / SQUARE] {
                row[part.start - 1] = FAR;
                row[part.end] = FAR;
            }
        }
    }
    for y in 0..ah {
        let (above, row) = ways.split_at_mut((y + 1) * wide);
        let above = &above[y * wide..];
        let row = &mut row[..wide];
        let place = ((area.min[1] + y) as u64) << 16 | area.min[0] as u64;
        let kinds = &kinds[(area.min[1] + y) * w + area.min[0]..][..aw];
        for part in &parts[y / SQUARE] {
            let own = row[part.clone()].iter_mut().zip(&kinds[part.start - 1..]);
            for ((way, k), x) in own.zip(part.start as u64 - 1..) {
                *way = (place + x) | if k & kind != 0 { 0 } else { FAR };
            }
            let from = part.start.max(columns.start + 1);
            let to = part.end.min(columns.end + 1);
            if !rows.contains(&y) || from >= to {
                continue;
            }
            let mut left = row[from - 1];
            let (mut before, mut over) = (above[from - 1], above[from]);
            for (way, after) in row[from..to].iter_mut().zip(&above[from + 1..to + 1]) {
                let best = (*way)
                    .min(before + step(CORNER, 1))
                    .min(over + step(SIDE, 2))
                    .min(after + step(CORNER, 3))
                    .min(left + step(SIDE, 4));
                left = best & WITHOUT_BY;
                *way = left;
                (before, over) = (over, *after);
            }
        }
    }
    for y in rows.rev() {
        let (row, below) = ways.split_at_mut((y + 2) * wide);
        let row = &mut row[(y + 1) * wide..];
        let below = &below[..wide];
        for part in parts[y / SQUARE].iter().rev() {
            let from = part.start.max(columns.start + 1);
            let to = part.end.min(columns.end + 1);
            if from >= to {
                continue;
            }
            let mut right = row[to];
            let (mut over, mut after) = (below[to - 1], below[to]);
            for (way, before) in row[from..to].iter_mut().zip(&below[from - 1..to - 1]).rev() {
                let best = (*way)
                    .min(right + step(SIDE, 1))
                    .min(before + step(CORNER, 2))
                    .min(over + step(SIDE, 3))
                    .min(after + step(CORNER, 4));
                right = best & WITHOUT_BY;
                *way = right;
                (after, over) = (over, *before);
            }
        }
    }
    ways
}

/// A clean-up brush along a path, on the foreground's side or the background's.
pub(super) struct Stroke {
    pub path: Outline,
    pub radius: f64,
    pub pressure: f64,
    pub background: bool,
}

/// What the brushes add up to: of the foreground, of the background.
pub(super) struct Strokes {
    pub area: Area,
    pub sums: Vec<[f32; 2]>,
}

impl Strokes {
    pub fn new(size: [usize; 2], strokes: &[Stroke]) -> Option<Self> {
        let reach = |s: &Stroke| (1.5 * s.radius + 0.5).floor().max(1.0) as i32;
        let dabs: Vec<_> = strokes
            .iter()
            .map(|s| s.path.dabs(s.radius / 3.0, reach(s), size))
            .collect();
        let mut min = size.map(|v| v as i32);
        let mut max = [0; 2];
        for (stroke, dabs) in strokes.iter().zip(&dabs) {
            for dab in dabs {
                for i in 0..2 {
                    min[i] = min[i].min(dab[i] - reach(stroke)).max(0);
                    max[i] = max[i].max(dab[i] + reach(stroke)).min(size[i] as i32);
                }
            }
        }
        if min[0] >= max[0] || min[1] >= max[1] {
            return None;
        }
        let area = Area {
            min: min.map(|v| v as usize),
            size: [0, 1].map(|i| (max[i] - min[i]) as usize),
        };
        let wide = area.size[0];
        let mut sums = vec![[0.0_f32; 2]; wide * area.size[1]];
        for (stroke, dabs) in strokes.iter().zip(&dabs) {
            let reach = reach(stroke);
            let side = usize::from(stroke.background);
            // A tenth at the radius.
            let bell: Vec<f32> = (-reach..reach)
                .map(|d| 10_f64.powf(-(f64::from(d) / stroke.radius).powi(2)) as f32)
                .collect();
            for &[x, y] in dabs {
                let from = (x - reach).max(min[0]);
                let to = (x + reach).min(max[0]);
                if from >= to {
                    continue;
                }
                let across = &bell[(from - x + reach) as usize..(to - x + reach) as usize];
                for row in (y - reach).max(min[1])..(y + reach).min(max[1]) {
                    let strength = stroke.pressure as f32 * bell[(row - y + reach) as usize];
                    let at = (row - min[1]) as usize * wide + (from - min[0]) as usize;
                    for (sum, bell) in sums[at..at + across.len()].iter_mut().zip(across) {
                        sum[side] += strength * bell;
                    }
                }
            }
        }
        Some(Self { area, sums })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn circle(x: f64, y: f64, r: f64) -> Outline {
        let t = r * 0.5519;
        let shape = BezierPath {
            vertices: vec![[x, y - r], [x + r, y], [x, y + r], [x - r, y]],
            in_tangents: vec![[-t, 0.], [0., -t], [t, 0.], [0., t]],
            out_tangents: vec![[t, 0.], [0., t], [-t, 0.], [0., -t]],
            closed: true,
            feather: Vec::new(),
        };
        Outline::new(&shape, (1.0, DVec2::ZERO)).unwrap()
    }

    /// Pixels nearly half covered, as After Effects 26.2.1 counts them.
    #[test]
    fn a_path_holds_the_pixels_it_does_in_ae() {
        let held_by = |r: f64| {
            let rows = held(&[circle(50., 60., r)], [160, 120]);
            move |x: usize, y: usize| rows[y].iter().filter(|at| **at <= x).count() % 2 == 1
        };
        let small = held_by(12.);
        for (x, y) in [(41, 51), (58, 51), (41, 68), (58, 68), (46, 48), (38, 56)] {
            assert!(small(x, y), "{x}, {y}");
        }
        assert!(!small(46, 47));
        for (x, y) in [(21, 50), (40, 31)] {
            assert!(!held_by(30.)(x, y), "{x}, {y}");
        }
    }

    /// What the sweeps leave out does not matter to any pixel that is read.
    #[test]
    fn what_is_not_needed_changes_nothing() {
        let size = [420, 300];
        let cases = [
            (vec![circle(200., 150., 90.)], vec![circle(200., 150., 99.)]),
            // Ways across the other side: its narrow parts, and between two of them.
            (
                vec![circle(60., 60., 20.)],
                vec![circle(60., 60., 40.), circle(330., 200., 60.)],
            ),
            (
                vec![circle(120., 150., 100.), circle(260., 150., 38.)],
                vec![circle(200., 150., 160.)],
            ),
            (vec![circle(4., 150., 80.)], vec![circle(0., 150., 120.)]),
        ];
        let mut left_out = false;
        for (inside, outside) in cases {
            let [inside, outside] = [inside, outside].map(|paths| held(&paths, size));
            let is = |rows: &[Vec<usize>], x, y: usize| {
                rows[y].iter().filter(|c| **c <= x).count() % 2 == 1
            };
            let kinds: Vec<u8> = (0..size[0] * size[1])
                .map(|i| match (i % size[0], i / size[0]) {
                    (x, y) if is(&inside, x, y) => INSIDE,
                    (x, y) if is(&outside, x, y) => OPEN,
                    _ => OUTSIDE,
                })
                .collect();
            let area = changing(&kinds, size);
            let [aw, ah] = area.size;
            for kind in [INSIDE, OUTSIDE] {
                let needed = needed(&kinds, size, area, kind);
                let some = nearest(&kinds, size, area, kind, &needed);
                let all = nearest(&kinds, size, area, kind, &vec![true; needed.len()]);
                left_out |= needed.contains(&false);
                let near = BLUR as usize;
                for (y, x) in (0..ah).flat_map(|y| (0..aw).map(move |x| (y, x))) {
                    let from = [area.min[0] + x, area.min[1] + y].map(|v| v.max(near) - near);
                    let read = (from[1]..(area.min[1] + y + near + 1).min(size[1])).any(|y| {
                        let row = &kinds[y * size[0]..][..size[0]];
                        row[from[0]..(area.min[0] + x + near + 1).min(size[0])].contains(&OPEN)
                    });
                    let at = (y + 1) * (aw + 2) + x + 1;
                    assert!(!read || some[at] == all[at], "{x}, {y} of {area:?}");
                }
            }
        }
        assert!(left_out);
    }
}
