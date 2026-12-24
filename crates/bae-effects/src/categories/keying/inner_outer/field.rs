//! What Inner/Outer Key gets from the paths alone: which pixels are certain, from which
//! certain pixel each other one takes its two colours, and the clean-up strokes. As After
//! Effects 26.2.1 finds it (measured with 119 settings).

use bae_model::{BezierPath, drawable};
use bae_render::mask::{polygons, to_bez_path};
use glam::DVec2;
use kurbo::Affine;

/// Certainly foreground, certainly background; neither: the edge is somewhere there.
const INSIDE: u8 = 1;
const OUTSIDE: u8 = 2;
/// So much of a pixel is covered by a path that holds it, found with so many lines.
const HELD: f32 = 0.4458;
const LINES: usize = 16;
/// How far the colours are blurred, and so read beside an uncertain pixel.
pub(super) const BLUR: i32 = 3;
/// The sweeps leave out the outermost pixels of the layer: those keep their own colour.
const MARGIN: usize = 2;
/// A step to the side and one across a corner: 1 and 1.4 pixels.
const SIDE: u32 = 5;
const CORNER: u32 = 7;
const FAR: u32 = u32::MAX / 2;
/// Set beside a place, whose 15 bits hold any layer: in the foreground's x that the pixel is
/// certainly inside, in its y that it or one within [`BLUR`] rows is uncertain, in the
/// background's x that it is certainly outside.
const MARK: u16 = 1 << 15;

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

/// Which pixels `paths` hold: a second one within the first takes its own out again.
fn held(paths: &[Outline], [w, h]: [usize; 2]) -> Vec<bool> {
    let mut out = vec![false; w * h];
    let mut row = vec![0.0_f32; w + 2];
    for path in paths {
        // Where the lines cross it, by line.
        let mut crossings: Vec<(u32, f32)> = Vec::new();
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
            row.fill(0.0);
            for pair in lines
                .chunk_by(|a, b| a.0 == b.0)
                .flat_map(|line| line.chunks_exact(2))
            {
                for (x, sign) in [(pair[0].1, 1.0), (pair[1].1, -1.0)] {
                    let part = x.fract();
                    row[x as usize] += sign * (1.0 - part);
                    row[x as usize + 1] += sign * part;
                }
            }
            let at = lines[0].0 as usize / LINES * w;
            let mut covered = 0.0;
            for (out, change) in out[at..at + w].iter_mut().zip(&row) {
                covered += change;
                *out ^= covered >= HELD * LINES as f32;
            }
        }
    }
    out
}

/// Where the edge may be, and where its pixels take their colours.
pub(super) struct Field {
    /// The pixels `places` has; the nearest of them says what one beside them is.
    pub area: Area,
    /// Of each, where on the layer its foreground's colour is and its background's, with
    /// [`MARK`]s.
    pub places: Vec<[u16; 4]>,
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
        if size.contains(&0) || size.iter().any(|&v| v >= usize::from(MARK)) {
            return None;
        }
        let mut kinds: Vec<u8> = Vec::with_capacity(w * h);
        if let Some(radius) = radius {
            let paths = if inside.is_empty() { outside } else { inside };
            let held = held(paths, size);
            kinds.extend(held.iter().map(|&held| if held { INSIDE } else { OUTSIDE }));
            for path in paths {
                open(&mut kinds, size, path, radius);
            }
        } else {
            let (inside, outside) = both(|| held(inside, size), || held(outside, size));
            kinds.extend((inside.iter().zip(&outside)).map(|(&inside, &outside)| {
                (if inside { INSIDE } else { 0 }) | (if outside { 0 } else { OUTSIDE })
            }));
        }
        let all = kinds.iter().fold(0, |all, kind| all | kind);
        if all != INSIDE | OUTSIDE || !kinds.contains(&0) {
            return None;
        }
        let area = changing(&kinds, size);
        let (fore, back) = both(
            || nearest(&kinds, size, area, INSIDE),
            || nearest(&kinds, size, area, OUTSIDE),
        );
        let [aw, ah] = area.size;
        let row = |y: usize| &kinds[(area.min[1] + y) * w + area.min[0]..][..aw];
        // How many uncertain pixels each column has from three rows above to three below.
        let blur = BLUR as usize;
        let mut near = vec![0_u8; aw];
        for y in 0..blur.min(ah) {
            (near.iter_mut().zip(row(y))).for_each(|(near, kind)| *near += u8::from(*kind == 0));
        }
        let mut places = Vec::with_capacity(aw * ah);
        let mark = |on: bool| if on { MARK } else { 0 };
        for y in 0..ah {
            if y + blur < ah {
                let below = near.iter_mut().zip(row(y + blur));
                below.for_each(|(near, kind)| *near += u8::from(*kind == 0));
            }
            if y > blur {
                let above = near.iter_mut().zip(row(y - blur - 1));
                above.for_each(|(near, kind)| *near -= u8::from(*kind == 0));
            }
            for x in 0..aw {
                let (kind, at) = (row(y)[x], y * aw + x);
                let [fore, back] = [fore[at], back[at]].map(|p| [p as u16, (p >> 16) as u16]);
                places.push([
                    fore[0] | mark(kind & INSIDE != 0),
                    fore[1] | mark(near[x] > 0),
                    back[0] | mark(kind & OUTSIDE != 0),
                    back[1],
                ]);
            }
        }
        Some(Self { area, places })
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
                kinds[at + from as usize..at + to as usize].fill(0);
            }
        }
    }
}

/// The uncertain pixels and those where `kinds` change, with what is read beside them.
fn changing(kinds: &[u8], [w, h]: [usize; 2]) -> Area {
    let (mut min, mut max) = ([w, h], [0; 2]);
    let mut above = &kinds[..w];
    for (y, row) in kinds.chunks_exact(w).enumerate() {
        let one = row.iter().all(|kind| *kind == row[0] && *kind != 0);
        if !one || row != above {
            let mut left = row[0];
            for (x, (&kind, &up)) in row.iter().zip(above).enumerate() {
                if kind == 0 || kind != left || kind != up {
                    min = [min[0].min(x.max(1) - 1), min[1].min(y.max(1) - 1)];
                    max = [max[0].max(x + 1), max[1].max(y + 1)];
                }
                left = kind;
            }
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

/// For each pixel of `area` the pixel of `kind` that two sweeps bring there, x and y: each
/// takes over its neighbour's if that makes its way shorter, first from above, then from
/// below.
fn nearest(kinds: &[u8], [w, h]: [usize; 2], area: Area, kind: u8) -> Vec<u32> {
    let [aw, ah] = area.size;
    // With a border that is never near.
    let wide = aw + 2;
    let mut far = vec![FAR; wide * (ah + 2)];
    let mut from = vec![0_u32; far.len()];
    for y in 0..ah {
        for x in 0..aw {
            let [lx, ly] = [area.min[0] + x, area.min[1] + y];
            let at = (y + 1) * wide + x + 1;
            from[at] = lx as u32 | (ly as u32) << 16;
            if kinds[ly * w + lx] & kind != 0 {
                far[at] = 0;
            }
        }
    }
    let swept = |min: usize, size: usize, long: usize| {
        let to = (min + size).min(long.saturating_sub(MARGIN));
        min.max(MARGIN)..to.max(min.max(MARGIN))
    };
    let rows = swept(area.min[1], ah, h);
    let columns = swept(area.min[0], aw, w);
    let index = |x: usize, y: usize| (y - area.min[1] + 1) * wide + x - area.min[0] + 1;
    let mut visit = |at: usize, beside: [(usize, u32); 4]| {
        let mut best = far[at];
        if best == 0 {
            return;
        }
        let mut place = from[at];
        for (other, step) in beside {
            let way = far[other] + step;
            if way < best {
                best = way;
                place = from[other];
            }
        }
        far[at] = best;
        from[at] = place;
    };
    for y in rows.clone() {
        for x in columns.clone() {
            let at = index(x, y);
            let up = at - wide;
            visit(
                at,
                [
                    (up - 1, CORNER),
                    (up, SIDE),
                    (up + 1, CORNER),
                    (at - 1, SIDE),
                ],
            );
        }
    }
    for y in rows.rev() {
        for x in columns.clone().rev() {
            let at = index(x, y);
            let down = at + wide;
            visit(
                at,
                [
                    (at + 1, SIDE),
                    (down - 1, CORNER),
                    (down, SIDE),
                    (down + 1, CORNER),
                ],
            );
        }
    }
    let mut out = Vec::with_capacity(aw * ah);
    for y in 0..ah {
        let at = (y + 1) * wide + 1;
        out.extend_from_slice(&from[at..at + aw]);
    }
    out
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
        let held_by = |r: f64| held(&[circle(50., 60., r)], [160, 120]);
        let small = held_by(12.);
        for (x, y) in [(41, 51), (58, 51), (41, 68), (58, 68), (46, 48), (38, 56)] {
            assert!(small[y * 160 + x], "{x}, {y}");
        }
        assert!(!small[47 * 160 + 46]);
        for (x, y) in [(21, 50), (40, 31)] {
            assert!(!held_by(30.)[y * 160 + x], "{x}, {y}");
        }
    }
}
