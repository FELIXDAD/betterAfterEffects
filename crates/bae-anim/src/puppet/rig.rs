//! A mesh bound to its pins, and where it goes when they move.
//!
//! Each vertex `v` goes to the mean of what every pin `j` does with it,
//! `A_j (v - p_j) + q_j`, by the pin's weight there. A Position pin gives its
//! place `q_j`, a Bend pin its matrix `A_j` (rotation and scale), an Advanced
//! pin both. The rest are the values that keep the triangles' edges closest to
//! what they were, turned: `sum w |edge' - R edge|^2`, the rotations `R` the
//! same for a group of triangles with similar weights. In turn the unknowns
//! are found for given rotations and the best rotations for those.

use std::ops::Range;
use std::sync::{Arc, OnceLock};

use glam::{DMat2, DVec2};

use super::{Mesh, Pin, cross, rounds};

/// The unknowns of a pin per coordinate: a row of its matrix, its place.
const PER_PIN: usize = 3;

/// A mesh and its pins' hold on it: all that stays the same while they move.
#[derive(Clone, Debug, Default)]
pub struct Rig {
    pub mesh: Mesh,
    parts: Vec<Part>,
    /// The Legacy engine's instead.
    pub(super) legacy: Vec<super::legacy::Part>,
    /// Each part's first triangle.
    starts: Vec<usize>,
    /// The order they are drawn in without Overlap pins, once it was asked for.
    plain: OnceLock<Arc<[u32]>>,
}

/// Vertices that hang together, and the pins on them. A part without pins
/// stays where it rests.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    vertices: Range<usize>,
    /// By their place among the effect's pins, and where they rest.
    pins: Vec<(usize, DVec2)>,
    /// Per vertex, each pin's.
    weights: Vec<f64>,
    /// `sum w g gT` over all edges, `g` what an edge takes from each unknown.
    energy: Vec<f64>,
    /// Per group of triangles `sum w g rT`, `r` the edge at rest.
    groups: Vec<Vec<DVec2>>,
}

/// An edge of a triangle with its weight.
#[derive(Clone, Copy, Debug)]
pub(super) struct Edge {
    pub ends: [usize; 2],
    pub weight: f64,
}

/// A part as its maker gives it.
pub(super) struct PartData {
    pub mesh: Mesh,
    pub pins: Vec<(usize, DVec2)>,
    pub weights: Vec<f64>,
    /// The groups' edges, three of each triangle.
    pub groups: Vec<Vec<Edge>>,
}

impl Rig {
    /// Puts a part's mesh after the others.
    pub(super) fn join(&mut self, mesh: &Mesh) {
        let from = self.mesh.rest.len() as u32;
        self.plain = OnceLock::new();
        self.starts.push(self.mesh.tris.len());
        let tris = mesh.tris.iter().map(|t| t.map(|v| v + from));
        self.mesh.tris.extend(tris);
        self.mesh.rest.extend(&mesh.rest);
    }

    pub(super) fn add(&mut self, data: PartData) {
        let from = self.mesh.rest.len();
        let (n, k) = (data.pins.len(), data.pins.len() * PER_PIN);
        let takes = |v: usize, a: usize| {
            let (j, what) = (a / PER_PIN, a % PER_PIN);
            let d = data.mesh.rest[v] - data.pins[j].1;
            data.weights[v * n + j] * [d.x, d.y, 1.0][what]
        };
        let mut energy = vec![0.0; k * k];
        let mut g = vec![0.0; k];
        let groups = data
            .groups
            .iter()
            .map(|edges| {
                let mut turn = vec![DVec2::ZERO; k];
                for e in edges {
                    let [i, j] = e.ends;
                    let r = data.mesh.rest[i] - data.mesh.rest[j];
                    for (a, g) in g.iter_mut().enumerate() {
                        *g = takes(i, a) - takes(j, a);
                    }
                    for a in 0..k {
                        turn[a] += e.weight * g[a] * r;
                        for b in 0..k {
                            energy[a * k + b] += e.weight * g[a] * g[b];
                        }
                    }
                }
                turn
            })
            .collect();
        self.join(&data.mesh);
        self.parts.push(Part {
            vertices: from..self.mesh.rest.len(),
            pins: data.pins,
            weights: data.weights,
            energy,
            groups,
        });
    }

    /// Which triangles are drawn over which, the last one on top. A later part
    /// covers the ones before it. In a part AE goes by where they rest: what is
    /// further right covers what is further left. An Overlap pin brings the
    /// triangles within its Extent, along the mesh's edges, before or behind all
    /// others by its In Front; how much matters only between pins. The other
    /// pins change nothing.
    pub fn drawing_order(&self, pins: &[Pin]) -> Arc<[u32]> {
        let mesh = &self.mesh;
        let plain = self.plain.get_or_init(|| {
            let right = |t: &[u32; 3]| t.iter().map(|v| mesh.rest[*v as usize].x).sum();
            let right: Vec<f64> = mesh.tris.iter().map(right).collect();
            self.sorted((0..mesh.tris.len() as u32).collect(), &right)
        });
        let mut over = pins.iter().filter(|p| p.lifts()).peekable();
        if over.peek().is_none() {
            return plain.clone();
        }
        let mut front = vec![0.0; mesh.tris.len()];
        for pin in over {
            for t in mesh.reached(pin.position, pin.extent) {
                front[t] += pin.in_front;
            }
        }
        self.sorted(plain.to_vec(), &front)
    }

    /// `order` with each part's triangles by what they have in `by`; those with
    /// the same stay as they are.
    fn sorted(&self, mut order: Vec<u32>, by: &[f64]) -> Arc<[u32]> {
        let ends = self.starts.iter().skip(1).copied().chain([order.len()]);
        for (from, to) in self.starts.iter().zip(ends) {
            order[*from..to].sort_by(|a, b| by[*a as usize].total_cmp(&by[*b as usize]));
        }
        order.into()
    }

    /// Where the vertices go with `pins`, the effect's in the same order as
    /// when the rig was made. `refinement`: Mesh Rotation Refinement.
    pub fn pose(&self, pins: &[Pin], refinement: f64) -> Vec<DVec2> {
        let mut out = self.mesh.rest.clone();
        for part in &self.legacy {
            part.pose(pins, &mut out);
        }
        for part in self.parts.iter().filter(|p| !p.pins.is_empty()) {
            let n = part.pins.len();
            let found = part.solve(pins, rounds(refinement));
            for v in part.vertices.clone() {
                let weights = &part.weights[(v - part.vertices.start) * n..][..n];
                out[v] = weights
                    .iter()
                    .zip(&part.pins)
                    .zip(found.as_chunks::<PER_PIN>().0)
                    .map(|((w, (_, rest)), x)| {
                        let d = self.mesh.rest[v] - *rest;
                        *w * (d.x * x[0] + d.y * x[1] + x[2])
                    })
                    .sum();
            }
        }
        out
    }
}

impl Part {
    /// The matrices (by column) and places of the pins.
    fn solve(&self, pins: &[Pin], rounds: usize) -> Vec<DVec2> {
        let k = self.pins.len() * PER_PIN;
        let mut x = vec![DVec2::ZERO; k];
        let mut free = vec![];
        let held = |i: usize| pins.get(i).is_none_or(|p| p.kind.holds());
        let nothing_holds = !self.pins.iter().any(|(i, _)| held(*i));
        for (j, (i, rest)) in self.pins.iter().enumerate() {
            let [across, down, at] = [0, 1, 2].map(|a| j * PER_PIN + a);
            let Some(pin) = pins.get(*i) else { continue };
            if pin.kind.turns() {
                let m = DMat2::from_scale_angle(
                    DVec2::splat(pin.scale / 100.0),
                    pin.rotation.to_radians(),
                );
                (x[across], x[down]) = (m.x_axis, m.y_axis);
            } else {
                free.extend([across, down]);
            }
            // Bend pins alone leave the mesh's place open: the first keeps
            // its own.
            if held(*i) || nothing_holds && j == 0 {
                x[at] = pin.position + (*rest - pin.rest);
            } else {
                free.push(at);
            }
        }
        let system = Cholesky::new(free.len(), |a, b| self.energy[free[a] * k + free[b]]);
        let known: Vec<DVec2> = free
            .iter()
            .map(|&a| (0..k).map(|b| self.energy[a * k + b] * x[b]).sum())
            .collect();
        let mut turns = vec![DVec2::X; self.groups.len()];
        for _ in 0..rounds {
            let mut b: Vec<DVec2> = free
                .iter()
                .zip(&known)
                .map(|(&a, known)| {
                    let turned: DVec2 = self
                        .groups
                        .iter()
                        .zip(&turns)
                        .map(|(g, turn)| turn.rotate(g[a]))
                        .sum();
                    turned - *known
                })
                .collect();
            system.solve(&mut b);
            for (&a, b) in free.iter().zip(b) {
                x[a] = b;
            }
            let mut moved = 0.0f64;
            for (g, turn) in self.groups.iter().zip(&mut turns) {
                let best: DVec2 = g
                    .iter()
                    .zip(&x)
                    .map(|(s, x)| DVec2::new(s.dot(*x), s.perp_dot(*x)))
                    .sum();
                let best = best.try_normalize().unwrap_or(DVec2::X);
                moved = moved.max(best.distance_squared(*turn));
                *turn = best;
            }
            if moved < 1e-24 {
                break;
            }
        }
        x
    }
}

/// A symmetric positive definite matrix taken apart (small and full).
struct Cholesky {
    n: usize,
    l: Vec<f64>,
}

impl Cholesky {
    fn new(n: usize, at: impl Fn(usize, usize) -> f64) -> Self {
        let mut l = vec![0.0; n * n];
        for i in 0..n {
            for j in 0..=i {
                let done: f64 = (0..j).map(|k| l[i * n + k] * l[j * n + k]).sum();
                // A direction nothing depends on stays put.
                l[i * n + j] = if i == j {
                    let d = at(i, i);
                    (d * (1.0 + 1e-12) - done).max(d * 1e-14 + 1e-30).sqrt()
                } else {
                    (at(i, j) - done) / l[j * n + j]
                };
            }
        }
        Self { n, l }
    }

    fn solve(&self, b: &mut [DVec2]) {
        let (n, l) = (self.n, &self.l);
        for i in 0..n {
            let done: DVec2 = (0..i).map(|k| l[i * n + k] * b[k]).sum();
            b[i] = (b[i] - done) / l[i * n + i];
        }
        for i in (0..n).rev() {
            let done: DVec2 = (i + 1..n).map(|k| l[k * n + i] * b[k]).sum();
            b[i] = (b[i] - done) / l[i * n + i];
        }
    }
}

/// The three edges of a triangle, each weighing half the cotangent of the
/// angle across from it.
pub(super) fn edges(rest: &[DVec2], t: [u32; 3]) -> [Edge; 3] {
    let t = t.map(|v| v as usize);
    let area = cross(rest[t[0]], rest[t[1]], rest[t[2]]).abs().max(1e-12);
    [0, 1, 2].map(|i| {
        let (a, b, c) = (t[i], t[(i + 1) % 3], t[(i + 2) % 3]);
        Edge {
            ends: [a, b],
            weight: (rest[a] - rest[c]).dot(rest[b] - rest[c]) / area / 2.0,
        }
    })
}
