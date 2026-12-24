//! Where Smear and Reshape move the layer, as After Effects 26.2.1 finds it (measured with
//! pictures whose colours tell their place, 80 settings; 0.1 to 0.2 pixels off on average).
//!
//! The layer has a lattice of as many cells across as down: 32, 64 or 128 by the Elasticity's
//! three groups of three. A node outside the boundary mask stays. Smear's nodes inside the
//! source mask go with it; Reshape holds the source mask's outline to the destination's with
//! springs. The others lie as a thin plate that bends as little as it can:
//! 20 u = 8 (four beside) - 2 (four across) - (four two away). That is swept in place, row by
//! row, from the lattice of 2 cells to each finer one, and not to the end: 40 times at most,
//! until nothing moves more than 0.02 pixels. What is left undone shows (a circle and a square
//! move what is far from them alike), so the sweeps are as AE's.

use bae_render::{IRect, RenderMask};
use kurbo::PathEl;

/// A closed outline in layer pixels.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Outline(Vec<[f64; 2]>);

/// The most sweeps of one lattice, and the movement (pixels) that ends them.
const SWEEPS: usize = 40;
const STILL: f64 = 0.02;
/// How many points of an outline have a spring.
const SPRINGS: usize = 20;
/// Nodes around the lattice, so that every node has its neighbours.
const EDGE: usize = 2;

impl Outline {
    /// A mask of the layer at `layer`, from that corner.
    pub fn new(mask: &RenderMask, layer: IRect) -> Option<Self> {
        let path = bae_render::mask::to_bez_path(&mask.shape);
        let mut points = Vec::new();
        bae_render::mask::flatten(path.elements().iter().copied(), 0.05, |el| {
            if let PathEl::MoveTo(p) | PathEl::LineTo(p) = el {
                points.push([p.x - f64::from(layer.x0), p.y - f64::from(layer.y0)]);
            }
        });
        Self::closed(points)
    }

    fn closed(mut points: Vec<[f64; 2]>) -> Option<Self> {
        if points.last() == points.first() {
            points.pop();
        }
        (points.len() > 2).then_some(Self(points))
    }

    fn edges(&self) -> impl Iterator<Item = ([f64; 2], [f64; 2])> + '_ {
        let next = self.0.iter().cycle().skip(1);
        self.0.iter().copied().zip(next.copied())
    }

    /// The middle of its box.
    pub fn center(&self) -> [f64; 2] {
        [0, 1].map(|k| {
            let along = self.0.iter().map(|p| p[k]);
            let (lo, hi) = (
                along.clone().fold(f64::INFINITY, f64::min),
                along.fold(f64::NEG_INFINITY, f64::max),
            );
            0.5 * (lo + hi)
        })
    }

    /// Where the row at `y` crosses it, in order, with the direction.
    fn crossings(&self, y: f64) -> Vec<(f64, i32)> {
        let mut out: Vec<_> = (self.edges())
            .filter(|(a, b)| (a[1] <= y) != (b[1] <= y))
            .map(|(a, b)| {
                let x = a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                (x, if a[1] <= y { 1 } else { -1 })
            })
            .collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out
    }

    /// `count` points, as far from each other along it, from its first.
    fn points(&self, count: usize) -> Vec<[f64; 2]> {
        let length = |(a, b): ([f64; 2], [f64; 2])| (b[0] - a[0]).hypot(b[1] - a[1]);
        let whole: f64 = self.edges().map(length).sum();
        let mut out = Vec::with_capacity(count);
        let mut gone = 0.0;
        for (a, b) in self.edges() {
            let long = length((a, b));
            while out.len() < count {
                let at = whole * out.len() as f64 / count as f64 - gone;
                if at > long {
                    break;
                }
                let t = if long > 0.0 { at / long } else { 0.0 };
                out.push([0, 1].map(|k| a[k] + t * (b[k] - a[k])));
            }
            gone += long;
        }
        out.resize(count, self.0[0]);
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
            crossings: outline.crossings(y),
            next: 0,
            winding: 0,
        }
    }

    fn inside(&mut self, x: f64) -> bool {
        while let Some((at, way)) = self.crossings.get(self.next)
            && *at <= x
        {
            self.winding += way;
            self.next += 1;
        }
        self.winding != 0
    }
}

/// What holds the layer.
pub(super) enum Held {
    /// Smear: what is inside goes to `offset`, turned (degrees) and scaled about its middle.
    Inside {
        source: Outline,
        offset: [f64; 2],
        rotation: f64,
        scale: f64,
    },
    /// Reshape: this outline to that one.
    Outline { from: Outline, to: Outline },
}

/// Where the nodes of the lattice go (pixels), row by row, `cells + 1` each.
pub(super) fn moves(
    size: [f64; 2],
    cells: usize,
    held: &Held,
    boundary: Option<&Outline>,
) -> Vec<[f32; 2]> {
    let mut coarse: Option<Lattice> = None;
    let mut n = 2;
    while n <= cells {
        let mut lattice = Lattice::new(size, n, held, boundary, coarse.as_ref());
        lattice.settle();
        coarse = Some(lattice);
        n *= 2;
    }
    let done = coarse.expect("at least one lattice");
    let rows = (0..=done.n).flat_map(|j| (0..=done.n).map(move |i| (i, j)));
    (rows.map(|(i, j)| done.at[done.index(i, j)].map(|v| v as f32))).collect()
}

/// A spring from a point between four nodes to where it belongs.
struct Spring {
    weights: [f64; 4],
    /// How far it is from there.
    left: [f64; 2],
}

struct Lattice {
    n: usize,
    stride: usize,
    /// How far each node has moved; [`EDGE`] more all around.
    at: Vec<[f64; 2]>,
    free: Vec<bool>,
    springs: Vec<Spring>,
    /// The springs at each node: which, and which of its four it is.
    pulls: Vec<(usize, usize, usize)>,
    /// Without a boundary the right and the lower edge are loose.
    loose: bool,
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
        size: [f64; 2],
        n: usize,
        held: &Held,
        boundary: Option<&Outline>,
        coarse: Option<&Lattice>,
    ) -> Self {
        let stride = n + 1 + 2 * EDGE;
        let mut out = Self {
            n,
            stride,
            at: vec![[0.0; 2]; stride * stride],
            free: vec![false; stride * stride],
            springs: Vec::new(),
            pulls: Vec::new(),
            loose: boundary.is_none(),
        };
        let place =
            |i: usize, j: usize| [i as f64 * size[0], j as f64 * size[1]].map(|v| v / n as f64);
        for j in 0..=n {
            // A node is as the pixel it is the corner of.
            let y = place(0, j)[1] + 0.5;
            let mut within = boundary.map(|b| Row::new(b, y));
            let mut goes = match held {
                Held::Inside { source, .. } => Some(Row::new(source, y)),
                Held::Outline { .. } => None,
            };
            for i in 0..=n {
                let node = out.index(i, j);
                let p = place(i, j);
                let x = p[0] + 0.5;
                // (Both see every place of the row.)
                let within = within.as_mut().is_none_or(|row| row.inside(x));
                if goes.as_mut().is_some_and(|row| row.inside(x)) {
                    out.at[node] = held.carried(p);
                } else if within {
                    out.free[node] = true;
                    out.at[node] = coarse.map_or([0.0; 2], |c| c.between(i, j));
                }
            }
        }
        if let Held::Outline { from, to } = held {
            for (from, to) in from.points(SPRINGS).into_iter().zip(to.points(SPRINGS)) {
                out.spring(size, from, to);
            }
        }
        out.pulls.sort_unstable();
        out
    }

    fn index(&self, i: usize, j: usize) -> usize {
        (j + EDGE) * self.stride + i + EDGE
    }

    /// What this lattice says at node `i`, `j` of one twice as fine.
    fn between(&self, i: usize, j: usize) -> [f64; 2] {
        let (i, j, right, down) = (i / 2, j / 2, i % 2, j % 2);
        let four = [(0, 0), (right, 0), (0, down), (right, down)];
        let four = four.map(|(r, d)| self.at[self.index(i + r, j + d)]);
        [0, 1].map(|k| four.iter().map(|m| m[k]).sum::<f64>() / 4.0)
    }

    /// The nodes of the cell that starts with `node`.
    fn corners(&self, node: usize) -> [usize; 4] {
        [node, node + 1, node + self.stride, node + self.stride + 1]
    }

    fn spring(&mut self, size: [f64; 2], from: [f64; 2], to: [f64; 2]) {
        let at = [0, 1].map(|k| from[k] / size[k] * self.n as f64);
        let cell = at.map(|v| (v.floor() as usize).min(self.n - 1));
        let [x, y] = [0, 1].map(|k| at[k] - cell[k] as f64);
        let weights = [(1.0 - x) * (1.0 - y), x * (1.0 - y), (1.0 - x) * y, x * y];
        let node = self.index(cell[0], cell[1]);
        let mut left = [0, 1].map(|k| to[k] - from[k]);
        for (corner, w) in self.corners(node).into_iter().zip(weights) {
            for k in 0..2 {
                left[k] -= w * self.at[corner][k];
            }
        }
        for (which, corner) in self.corners(node).into_iter().enumerate() {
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
        let mut sum = [0.0; 2];
        let mut weight = 20.0;
        for (right, down, w) in NEIGHBOURS {
            let there = node as isize + right + down * self.stride as isize;
            let there = self.at[there as usize];
            sum[0] += w * there[0];
            sum[1] += w * there[1];
        }
        if self.loose && (i + EDGE > self.n || j + EDGE > self.n) {
            for (right, down, w) in NEIGHBOURS {
                let (x, y) = (i as isize + right, j as isize + down);
                let (last, before) = (self.n as isize, x < 0 || y < 0);
                if !before && (x > last || y > last) {
                    weight -= w;
                }
            }
        }
        let was = self.at[node];
        for &(_, spring, corner) in &self.pulls[pulls.clone()] {
            let spring = &self.springs[spring];
            let w = strength * spring.weights[corner];
            weight += w * spring.weights[corner];
            for k in 0..2 {
                sum[k] += w * (spring.left[k] + spring.weights[corner] * was[k]);
            }
        }
        let now = sum.map(|v| v / weight);
        let by = [now[0] - was[0], now[1] - was[1]];
        self.at[node] = now;
        for &(_, spring, corner) in &self.pulls[pulls] {
            let spring = &mut self.springs[spring];
            for k in 0..2 {
                spring.left[k] -= spring.weights[corner] * by[k];
            }
        }
        by[0].abs().max(by[1].abs())
    }
}

impl Held {
    /// How far `p`, inside the source mask, goes.
    fn carried(&self, p: [f64; 2]) -> [f64; 2] {
        let Held::Inside {
            source,
            offset,
            rotation,
            scale,
        } = self
        else {
            return [0.0; 2];
        };
        let c = source.center();
        let (sin, cos) = rotation.to_radians().sin_cos();
        let [x, y] = [p[0] - c[0], p[1] - c[1]].map(|v| v * scale);
        [
            x * cos - y * sin + offset[0] - p[0],
            x * sin + y * cos + offset[1] - p[1],
        ]
    }
}
