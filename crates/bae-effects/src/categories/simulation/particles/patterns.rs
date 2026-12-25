//! The patterns Shatter breaks a layer by, and the pieces of a layer broken by one.
use bae_render::model::extrude::{P, triangulate};
use glam::{DMat2, DVec2};
use std::collections::HashSet;
use std::sync::OnceLock;

/// Tilings, a line each: the number in the menu; how large a unit is, in tiles across and
/// down; the two steps after which it repeats, in units; the shapes of one repeat, from the
/// point that Shatter's Origin is. All but one are what AE 26.2.1 draws, regular shapes
/// worked out from their geometry. Glass (8) is BAE's own web of cracks: AE's is a drawing.
const TILINGS: &str = include_str!("patterns.tsv");
/// Pieces of a layer at most (Repetitions 200, Stars & Triangles, a square layer).
const MOST: usize = 1 << 20;

struct Tiling {
    number: i64,
    unit: DVec2,
    steps: [DVec2; 2],
    shapes: Vec<Vec<DVec2>>,
}

fn tilings() -> &'static [Tiling] {
    static READ: OnceLock<Vec<Tiling>> = OnceLock::new();
    READ.get_or_init(|| {
        let number = |s: &str| s.parse::<f64>().unwrap();
        let pair = |s: &str| {
            let (x, y) = s.split_once(',').unwrap();
            DVec2::new(number(x), number(y))
        };
        let read = |line: &str| {
            let part: Vec<_> = line.split('\t').collect();
            let shape = |s: &str| s.split(' ').map(pair).collect();
            Tiling {
                number: number(part[0]) as i64,
                unit: DVec2::new(number(part[1]), number(part[2])),
                steps: [pair(part[3]), pair(part[4])],
                shapes: part[5].split(';').map(shape).collect(),
            }
        };
        TILINGS.lines().map(read).collect()
    })
}

/// A shape, around a point of its own.
pub(super) struct Shape {
    pub corners: Vec<DVec2>,
    /// Of its corners.
    pub triangles: Vec<[usize; 3]>,
    pub middle: DVec2,
    pub area: f64,
    /// The sums of x y and of y² - x² about its middle, of that of x² + y².
    pub lopsided: DVec2,
    /// Where there are pieces of this shape, in pixels of the layer from its corner.
    pub at: Vec<DVec2>,
    /// They stay there whatever happens.
    pub fixed: bool,
}

fn area(p: &[DVec2]) -> f64 {
    let next = p.iter().cycle().skip(1);
    p.iter().zip(next).map(|(a, b)| a.perp_dot(*b)).sum::<f64>() * 0.5
}

impl Shape {
    /// `None`: there is nothing of it.
    pub fn new(corners: Vec<DVec2>) -> Option<Self> {
        let all = area(&corners);
        if corners.len() < 3 || all <= 1e-9 {
            return None;
        }
        // (From a corner of its own: numbers as small as it.)
        let from = corners[0];
        let mut sum = DVec2::ZERO;
        let mut squares = DVec2::ZERO;
        let mut product = 0.;
        for (a, b) in corners.iter().zip(corners.iter().cycle().skip(1)) {
            let (a, b) = (*a - from, *b - from);
            let twice = a.perp_dot(b);
            sum += (a + b) * twice;
            squares += (a * a + a * b + b * b) * twice;
            product += (2. * (a.x * a.y + b.x * b.y) + a.x * b.y + a.y * b.x) * twice;
        }
        let middle = sum / (6. * all);
        let squares = squares / 12. - middle * middle * all;
        let product = product / 24. - middle.x * middle.y * all;
        let whole = squares.element_sum().max(1e-12);
        let points: Vec<P> = corners.iter().map(|p| p.to_array()).collect();
        Some(Self {
            triangles: triangulate(&points),
            middle: from + middle,
            lopsided: DVec2::new(product, squares.y - squares.x) / whole,
            area: all,
            corners,
            at: Vec::new(),
            fixed: false,
        })
    }

    /// Its edges, but not those there and back that lead to a hole.
    pub fn walls(&self) -> Vec<[usize; 2]> {
        let n = self.corners.len();
        let bits = |i: usize| self.corners[i].to_array().map(f64::to_bits);
        let edges = (0..n).map(|i| [i, (i + 1) % n]);
        let there: HashSet<_> = edges.clone().map(|[a, b]| (bits(a), bits(b))).collect();
        edges
            .filter(|&[a, b]| !there.contains(&(bits(b), bits(a))))
            .collect()
    }
}

/// What of `shape` is on a layer of `size`.
fn clipped(shape: Vec<DVec2>, size: DVec2) -> Vec<DVec2> {
    let mut shape = shape;
    for (axis, limit, sign) in [(0, 0., 1.), (0, size.x, -1.), (1, 0., 1.), (1, size.y, -1.)] {
        let inside = |p: DVec2| (p[axis] - limit) * sign;
        let mut left = Vec::with_capacity(shape.len() + 2);
        for (i, &b) in shape.iter().enumerate() {
            let a = shape[(i + shape.len() - 1) % shape.len()];
            let (from, to) = (inside(a), inside(b));
            if (from > 0. && to < 0.) || (from < 0. && to > 0.) {
                let mut cut = a.lerp(b, from / (from - to));
                cut[axis] = limit;
                left.push(cut);
            }
            if to >= 0. {
                left.push(b);
            }
        }
        left.dedup();
        shape = left;
        if shape.len() < 3 {
            return Vec::new();
        }
    }
    shape
}

/// How a layer breaks into a pattern.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Break {
    pub pattern: i64,
    pub size: DVec2,
    /// How large a tile is, in pixels.
    pub tile: f64,
    /// In radians, clockwise.
    pub turned: f64,
    pub origin: DVec2,
}

impl Break {
    /// The shapes of the pieces, and where each is.
    pub fn shapes(&self) -> Vec<Shape> {
        let all = tilings();
        // (A number the menu does not have: Bricks, as a new effect.)
        let tiling = all
            .iter()
            .find(|t| t.number == self.pattern)
            .unwrap_or(&all[0]);
        let turn = DMat2::from_angle(self.turned);
        let place = |p: DVec2| turn * (p * tiling.unit * self.tile);
        let steps = tiling.steps.map(place);
        // Which repeats reach the layer.
        let repeats = DMat2::from_cols(steps[0], steps[1]).inverse();
        let corners = [(0., 0.), (1., 0.), (0., 1.), (1., 1.)]
            .map(|(x, y)| repeats * (DVec2::new(x, y) * self.size - self.origin));
        let low = corners.into_iter().fold(DVec2::INFINITY, DVec2::min);
        let high = corners.into_iter().fold(DVec2::NEG_INFINITY, DVec2::max);
        let mut shapes = Vec::new();
        let mut cut = Vec::new();
        for shape in &tiling.shapes {
            let shape: Vec<DVec2> = shape.iter().map(|p| place(*p)).collect();
            let Some(mut whole) = Shape::new(shape) else {
                continue;
            };
            let bounds = |by: &dyn Fn(DVec2) -> DVec2| {
                let all = whole.corners.iter().map(|p| by(*p));
                all.fold((DVec2::INFINITY, DVec2::NEG_INFINITY), |(a, b), p| {
                    (a.min(p), b.max(p))
                })
            };
            let (left, right) = bounds(&|p| p);
            let (first, last) = bounds(&|p| repeats * p);
            let from = (low - last).floor().as_i64vec2();
            let to = (high - first).ceil().as_i64vec2();
            for i in from.x..=to.x {
                for j in from.y..=to.y {
                    let at = self.origin + steps[0] * i as f64 + steps[1] * j as f64;
                    let (a, b) = (left + at, right + at);
                    if a.cmpge(self.size).any() || b.cmple(DVec2::ZERO).any() {
                        continue;
                    }
                    if a.cmpge(DVec2::ZERO).all() && b.cmple(self.size).all() {
                        whole.at.push(at);
                        continue;
                    }
                    let all = whole.corners.iter().map(|p| *p + at).collect();
                    let part = Shape::new(clipped(all, self.size));
                    cut.extend(part.filter(|p| p.area > 1e-6 * whole.area).map(|mut p| {
                        p.at.push(DVec2::ZERO);
                        p
                    }));
                }
            }
            if whole.at.len() + shapes.len() + cut.len() > MOST {
                break;
            }
            shapes.push(whole);
        }
        shapes.retain(|s| !s.at.is_empty());
        shapes.extend(cut);
        shapes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where a shape's middle is and how lopsided it is: half a square.
    #[test]
    fn a_triangle_is_lopsided() {
        let at = DVec2::new(100., 50.);
        let corners = [(0., 0.), (12., 0.), (0., 12.)].map(|(x, y)| DVec2::new(x, y) + at);
        let s = Shape::new(corners.to_vec()).unwrap();
        assert!(s.middle.distance(at + 4.) < 1e-9 && s.area == 72.);
        assert!(s.lopsided.distance(DVec2::new(-0.25, 0.)) < 1e-9);
    }

    /// Every pattern covers a layer once, however it lies, and Squares and Bricks as in AE
    /// 26.2.1: a tile around the origin, two bricks one after the other.
    #[test]
    fn every_pattern_covers_the_layer_once() {
        for number in 3..=22 {
            for (turned, origin) in [(0., DVec2::new(320., 180.)), (0.7, DVec2::new(11., 300.))] {
                let size = DVec2::new(640., 360.);
                let how = Break {
                    pattern: number,
                    size,
                    tile: 64.,
                    turned,
                    origin,
                };
                let shapes = how.shapes();
                let one = |s: &Shape| s.area * s.at.len() as f64;
                let all: f64 = shapes.iter().map(one).sum();
                assert!((all / (640. * 360.) - 1.).abs() < 1e-6, "{number}: {all}");
                for s in &shapes {
                    let triangle = |t: &[usize; 3]| area(&t.map(|i| s.corners[i]));
                    let filled: f64 = s.triangles.iter().map(triangle).sum();
                    assert!((filled / s.area - 1.).abs() < 1e-6, "{number}: {filled}");
                }
            }
        }
        let count = |pattern| {
            let how = Break {
                pattern,
                size: DVec2::new(640., 360.),
                tile: 64.,
                turned: 0.,
                origin: DVec2::new(320., 180.),
            };
            how.shapes().iter().map(|s| s.at.len()).sum::<usize>()
        };
        assert_eq!([18, 3].map(count), [11 * 7, 11 * 9 + 10 * 8]);
    }
}
