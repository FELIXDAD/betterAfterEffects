//! Where Smear and Reshape move the layer, as After Effects 26.2.1 finds it (measured with
//! pictures whose colours tell their place, 80 settings; 0.05 to 0.2 pixels off on average,
//! 0.5 for a shape that turns into quite another).
//!
//! The layer has a lattice of as many cells across as down: 32, 64 or 128 by the Elasticity's
//! three groups of three. A node outside the boundary mask stays. Smear's nodes inside the
//! source mask go with it; Reshape holds the source mask's outline to the destination's with
//! springs. The others lie as a thin plate that bends as little as it can:
//! 20 u = 8 (four beside) - 2 (four across) - (four two away). That is swept in place, row by
//! row, from the lattice of 2 cells to each finer one, and not to the end: 40 times at most,
//! until nothing moves more than 0.02 pixels. What is left undone shows (a circle and a square
//! move what is far from them alike), so the sweeps are as AE's. Where the lattice would fold
//! over, the way is gone in two halves, and those again.

use bae_model::BezierPath;
use bae_render::IRect;
use glam::{DAffine2, DVec2};

/// A closed outline in layer pixels.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Outline {
    points: Vec<DVec2>,
    /// The mean of the mask's vertices: what it turns about, and what goes to the offset.
    center: DVec2,
}

/// The most sweeps of one lattice, and the movement (pixels) that ends them.
const SWEEPS: usize = 40;
const STILL: f64 = 0.02;
/// How many points of an outline have a spring.
const SPRINGS: usize = 20;
/// In how many straight pieces a curve of a mask goes.
const PIECES: usize = 16;
/// The lattice folds where a cell has less than this of its area.
const FOLDED: f64 = -0.05;
/// How often a way is halved at most.
const HALVED: usize = 4;
/// How many nodes away a node has neighbours.
const EDGE: usize = 2;
/// A node on a left or upper edge is inside, one on a right or lower edge is not.
const JUST: f64 = 1e-7;

impl Outline {
    /// A mask of the layer at `layer`, from that corner.
    pub fn new(shape: &BezierPath, layer: IRect) -> Option<Self> {
        let corner = DVec2::new(layer.x0.into(), layer.y0.into());
        let vertices: Vec<_> = (shape.vertices.iter())
            .map(|v| DVec2::from_array(v.map(bae_model::drawable)) - corner)
            .collect();
        let count = vertices.len();
        if count < 3 {
            return None;
        }
        let tangent = |list: &[[f64; 2]], i: usize| {
            let t = list.get(i).copied().unwrap_or_default();
            DVec2::from_array(t.map(bae_model::drawable))
        };
        let center = vertices.iter().sum::<DVec2>() / count as f64;
        let mut points = Vec::with_capacity(count * PIECES);
        let mut curved = false;
        for (i, &a) in vertices.iter().enumerate() {
            let next = (i + 1) % count;
            let b = vertices[next];
            points.push(a);
            let out = tangent(&shape.out_tangents, i);
            let into = tangent(&shape.in_tangents, next);
            if out == DVec2::ZERO && into == DVec2::ZERO {
                continue;
            }
            curved = true;
            points.extend((1..PIECES).map(|k| {
                let t = k as f64 / PIECES as f64;
                let u = 1.0 - t;
                a * u.powi(3)
                    + (a + out) * (3.0 * u * u * t)
                    + (b + into) * (3.0 * u * t * t)
                    + b * t.powi(3)
            }));
        }
        if curved {
            // A node at the tip of a curve is outside, but for the first vertex.
            for p in &mut points[1..] {
                *p += (center - *p) * 1e-6;
            }
        }
        Some(Self { points, center })
    }

    fn moved(&self, by: DAffine2) -> Self {
        let points = self.points.iter().map(|p| by.transform_point2(*p));
        Self {
            points: points.collect(),
            center: by.transform_point2(self.center),
        }
    }

    fn edges(&self) -> impl Iterator<Item = (DVec2, DVec2)> + '_ {
        let next = self.points.iter().cycle().skip(1);
        self.points.iter().copied().zip(next.copied())
    }

    /// Where the row at `y` crosses it, in order, with the direction.
    fn crossings(&self, y: f64) -> Vec<(f64, i32)> {
        let mut out: Vec<_> = (self.edges())
            .filter(|(a, b)| (a.y <= y) != (b.y <= y))
            .map(|(a, b)| {
                let x = a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x);
                (x, if a.y <= y { 1 } else { -1 })
            })
            .collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out
    }

    /// `count` points, as far from each other along it, from its first.
    fn along(&self, count: usize) -> Vec<DVec2> {
        let whole: f64 = self.edges().map(|(a, b)| a.distance(b)).sum();
        let mut out = Vec::with_capacity(count);
        let mut gone = 0.0;
        for (a, b) in self.edges() {
            let long = a.distance(b);
            while out.len() < count {
                let at = whole * out.len() as f64 / count as f64 - gone;
                if at > long {
                    break;
                }
                out.push(if long > 0.0 { a.lerp(b, at / long) } else { a });
            }
            gone += long;
        }
        out.resize(count, self.points[0]);
        out
    }
}

/// Whether `x` is inside, for rising `x` of one row.
struct Row {
    crossings: Vec<(f64, i32)>,
    next: usize,
    winding: i32,
}

impl Row {
    fn new(outline: &Outline, y: f64) -> Self {
        Self {
            crossings: outline.crossings(y + JUST),
            next: 0,
            winding: 0,
        }
    }

    fn inside(&mut self, x: f64) -> bool {
        while let Some((at, way)) = self.crossings.get(self.next)
            && *at <= x + JUST
        {
            self.winding += way;
            self.next += 1;
        }
        self.winding != 0
    }
}

/// What holds the layer.
pub(super) enum Held {
    /// Smear: what is inside goes to `offset`, turned (degrees) and scaled about its center.
    Inside {
        source: Outline,
        offset: DVec2,
        rotation: f64,
        scale: f64,
    },
    /// Reshape: this outline to that one.
    Outline { from: Outline, to: Outline },
}

/// A part of the way.
struct Part {
    /// The source mask at its start, and how what is in it goes on.
    inside: Option<(Outline, DAffine2)>,
    /// From where to where the springs pull.
    springs: Vec<(DVec2, DVec2)>,
}

impl Held {
    fn part(&self, from: f64, to: f64) -> Part {
        match self {
            Self::Inside {
                source,
                offset,
                rotation,
                scale,
            } => {
                let at = |share: f64| {
                    DAffine2::from_scale_angle_translation(
                        DVec2::splat(1.0 + share * (scale - 1.0)),
                        (share * rotation).to_radians(),
                        source.center.lerp(*offset, share),
                    ) * DAffine2::from_translation(-source.center)
                };
                let start = at(from);
                Part {
                    inside: Some((source.moved(start), at(to) * start.inverse())),
                    springs: Vec::new(),
                }
            }
            Self::Outline { from: a, to: b } => {
                let pairs = a.along(SPRINGS).into_iter().zip(b.along(SPRINGS));
                Part {
                    inside: None,
                    springs: pairs
                        .map(|(a, b)| (a.lerp(b, from), a.lerp(b, to)))
                        .collect(),
                }
            }
        }
    }
}

/// Where the nodes of the lattice go (pixels), row by row, `cells + 1` each.
pub(super) fn moves(
    size: DVec2,
    cells: usize,
    held: &Held,
    boundary: Option<&Outline>,
) -> Vec<[f32; 2]> {
    let nodes = (0..=cells).flat_map(|j| (0..=cells).map(move |i| [i, j]));
    let start: Vec<_> = (nodes)
        .map(|n| DVec2::from_array(n.map(|v| v as f64)) * size / cells as f64)
        .collect();
    let mut at = start.clone();
    // The parts still to go, the next one last, and how often each was halved.
    let mut parts = vec![(0.0, 1.0, 0)];
    while let Some((from, to, halved)) = parts.pop() {
        let part = held.part(from, to);
        let mut coarse: Option<Lattice> = None;
        let mut n = 2;
        while n <= cells {
            let mut lattice = Lattice::new(size, n, &part, boundary, coarse.as_ref());
            lattice.settle();
            coarse = Some(lattice);
            n *= 2;
        }
        let lattice = coarse.expect("at least one lattice");
        if lattice.smallest_cell(size) < FOLDED {
            // Not even a small step goes: it ends there.
            if halved == HALVED {
                break;
            }
            let middle = 0.5 * (from + to);
            parts.extend([(middle, to, halved + 1), (from, middle, halved + 1)]);
            continue;
        }
        for p in &mut at {
            *p += lattice.at(*p, size);
        }
    }
    let by = at.iter().zip(&start).map(|(to, from)| *to - *from);
    by.map(|v| v.as_vec2().to_array()).collect()
}

/// A spring from a point between four nodes to where it belongs.
struct Spring {
    weights: [f64; 4],
    /// How far it is from there.
    left: DVec2,
}

struct Lattice {
    n: usize,
    stride: usize,
    /// How far each node has moved.
    moved: Vec<DVec2>,
    free: Vec<bool>,
    springs: Vec<Spring>,
    /// The springs at each node: which, and which of its four it is.
    pulls: Vec<(usize, usize, usize)>,
}

/// The neighbours a node lies between, and their weights.
const NEIGHBOURS: [(isize, isize, f64); 12] = [
    (0, -1, 8.0),
    (0, 1, 8.0),
    (-1, 0, 8.0),
    (1, 0, 8.0),
    (-1, -1, -2.0),
    (1, -1, -2.0),
    (-1, 1, -2.0),
    (1, 1, -2.0),
    (0, -2, -1.0),
    (0, 2, -1.0),
    (-2, 0, -1.0),
    (2, 0, -1.0),
];

impl Lattice {
    fn new(
        size: DVec2,
        n: usize,
        part: &Part,
        boundary: Option<&Outline>,
        coarse: Option<&Lattice>,
    ) -> Self {
        let stride = n + 1;
        let mut out = Self {
            n,
            stride,
            moved: vec![DVec2::ZERO; stride * stride],
            free: vec![false; stride * stride],
            springs: Vec::new(),
            pulls: Vec::new(),
        };
        let place = |i: usize, j: usize| DVec2::new(i as f64, j as f64) * size / n as f64;
        for j in 0..=n {
            let y = place(0, j).y;
            let mut within = boundary.map(|b| Row::new(b, y));
            let mut goes = (part.inside.as_ref()).map(|(mask, by)| (Row::new(mask, y), by));
            for i in 0..=n {
                let node = out.index(i, j);
                let p = place(i, j);
                // (Both see every place of the row.)
                let within = within.as_mut().is_none_or(|row| row.inside(p.x));
                let by = goes
                    .as_mut()
                    .and_then(|(row, by)| row.inside(p.x).then_some(by));
                if let Some(by) = by {
                    out.moved[node] = by.transform_point2(p) - p;
                } else if within {
                    out.free[node] = true;
                    out.moved[node] = coarse.map_or(DVec2::ZERO, |c| c.between(i, j));
                }
            }
        }
        for (from, to) in &part.springs {
            out.spring(*from * n as f64 / size, *to - *from);
        }
        out.pulls.sort_unstable();
        out
    }

    fn index(&self, i: usize, j: usize) -> usize {
        j * self.stride + i
    }

    /// What this lattice says at node `i`, `j` of one twice as fine.
    fn between(&self, i: usize, j: usize) -> DVec2 {
        let (i, j, right, down) = (i / 2, j / 2, i % 2, j % 2);
        let four = [(0, 0), (right, 0), (0, down), (right, down)];
        let four = four.map(|(r, d)| self.moved[self.index(i + r, j + d)]);
        four.iter().sum::<DVec2>() / 4.0
    }

    /// How far `p` goes, smooth between the nodes (as `draw.wgsl` has it).
    fn at(&self, p: DVec2, size: DVec2) -> DVec2 {
        let p = p.clamp(DVec2::ZERO, size) * self.n as f64 / size;
        let cell = p.floor().min(DVec2::splat(self.n as f64 - 1.0));
        let weights = |t: f64| {
            let (t2, t3) = (t * t, t * t * t);
            [
                0.5 * (2.0 * t2 - t - t3),
                0.5 * (2.0 - 5.0 * t2 + 3.0 * t3),
                0.5 * (t + 4.0 * t2 - 3.0 * t3),
                0.5 * (t3 - t2),
            ]
        };
        let (x, y) = (weights(p.x - cell.x), weights(p.y - cell.y));
        let node = |at: f64, k: usize| (at + k as f64 - 1.0).clamp(0.0, self.n as f64) as usize;
        let mut sum = DVec2::ZERO;
        for (j, y) in y.into_iter().enumerate() {
            for (i, x) in x.into_iter().enumerate() {
                sum += self.moved[self.index(node(cell.x, i), node(cell.y, j))] * x * y;
            }
        }
        sum
    }

    /// What is left of the cell that shrinks most, as a share of its area: less than nothing
    /// where the lattice folds.
    fn smallest_cell(&self, size: DVec2) -> f64 {
        let cell = size / self.n as f64;
        let cells = (0..self.n).flat_map(|j| (0..self.n).map(move |i| (i, j)));
        let left = cells.map(|(i, j)| {
            let here = self.moved[self.index(i, j)];
            let across = self.moved[self.index(i + 1, j)] - here + DVec2::new(cell.x, 0.0);
            let down = self.moved[self.index(i, j + 1)] - here + DVec2::new(0.0, cell.y);
            across.perp_dot(down)
        });
        left.fold(f64::INFINITY, f64::min) / (cell.x * cell.y)
    }

    /// The nodes of the cell that starts with `node`.
    fn corners(&self, node: usize) -> [usize; 4] {
        [node, node + 1, node + self.stride, node + self.stride + 1]
    }

    /// A spring at `at` (in cells) that wants to go `left`.
    fn spring(&mut self, at: DVec2, mut left: DVec2) {
        let last = DVec2::splat(self.n as f64 - 1.0);
        let cell = at.floor().clamp(DVec2::ZERO, last);
        let [x, y] = (at - cell).to_array();
        let weights = [(1.0 - x) * (1.0 - y), x * (1.0 - y), (1.0 - x) * y, x * y];
        let node = self.index(cell.x as usize, cell.y as usize);
        for (which, corner) in self.corners(node).into_iter().enumerate() {
            left -= self.moved[corner] * weights[which];
            self.pulls.push((corner, self.springs.len(), which));
        }
        self.springs.push(Spring { weights, left });
    }

    /// Sweeps until it is nearly still.
    fn settle(&mut self) {
        // The springs get stronger with the lattice.
        let strength = self.n as f64;
        for _ in 0..SWEEPS {
            let mut most = 0.0_f64;
            let mut pull = 0;
            for j in 0..=self.n {
                for i in 0..=self.n {
                    let node = self.index(i, j);
                    let first = pull;
                    while self.pulls.get(pull).is_some_and(|p| p.0 == node) {
                        pull += 1;
                    }
                    if self.free[node] {
                        most = most.max(self.relax((i, j), node, first..pull, strength));
                    }
                }
            }
            if most < STILL {
                break;
            }
        }
    }

    /// Puts one node where its neighbours and springs want it: how far that was.
    fn relax(
        &mut self,
        (i, j): (usize, usize),
        node: usize,
        pulls: std::ops::Range<usize>,
        strength: f64,
    ) -> f64 {
        // Beyond the edge of the layer lies what is on it.
        let near = |v: usize| v < EDGE || v + EDGE > self.n;
        let edge = near(i) || near(j);
        let last = self.n as isize;
        let mut sum = DVec2::ZERO;
        let mut weight = 20.0;
        for (right, down, w) in NEIGHBOURS {
            let there = if edge {
                let on = |v: usize, by: isize| (v as isize + by).clamp(0, last) as usize;
                self.index(on(i, right), on(j, down))
            } else {
                (node as isize + right + down * self.stride as isize) as usize
            };
            sum += self.moved[there] * w;
        }
        let was = self.moved[node];
        for &(_, spring, corner) in &self.pulls[pulls.clone()] {
            let spring = &self.springs[spring];
            let share = spring.weights[corner];
            weight += strength * share * share;
            sum += (spring.left + was * share) * (strength * share);
        }
        let by = sum / weight - was;
        self.moved[node] += by;
        for &(_, spring, corner) in &self.pulls[pulls] {
            let spring = &mut self.springs[spring];
            spring.left -= by * spring.weights[corner];
        }
        by.abs().max_element()
    }
}
