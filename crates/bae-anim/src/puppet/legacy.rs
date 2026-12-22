//! AE's Legacy engine: as-rigid-as-possible shape manipulation (Igarashi et
//! al. 2005), one pass. First each triangle's corners keep their place
//! relative to the opposite edge, turned and scaled as it may be; then every
//! triangle takes only the turn from that and the edges come as close to
//! their own length and direction as they can. A pin holds the vertex closest
//! to it. Starch pins let the triangles around them weigh more in both.

use std::ops::Range;

use glam::DVec2;

use super::envelope::{Apart, Envelope, along};
use super::{Mesh, Pin, PinKind, Rig, along_edges};

/// What a triangle weighs with a Starch pin's Amount 1 around it.
const STARCH: f64 = 100.0;
/// The most a triangle weighs, however much starch there is.
const STIFFEST: f64 = 10_000.0;

/// Vertices that hang together, and the pins on them. Without pins they stay
/// where they rest, with one they move along.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Part {
    vertices: Range<usize>,
    mesh: Mesh,
    /// By their place among the effect's pins, and the vertex each is on.
    pins: Vec<(usize, usize)>,
    solver: Option<Solver>,
}

/// The two steps' matrices, over the vertices in their order along the mesh.
#[derive(Clone, Debug, PartialEq)]
struct Solver {
    row: Vec<usize>,
    /// Per triangle.
    weights: Vec<f64>,
    /// Both coordinates of each vertex in turn.
    similar: (Envelope, Apart),
    /// Each coordinate for itself.
    rigid: (Envelope, Apart),
}

impl Rig {
    /// `mesh` as the Legacy engine binds it: `pins` do not change it.
    pub fn legacy(mesh: &Mesh, pins: &[Pin]) -> Rig {
        let mut on: Vec<(usize, usize)> = vec![];
        for (i, pin) in pins.iter().enumerate().filter(|(_, p)| pulls(p)) {
            // Two pins on one vertex: the first has it.
            if let Some(v) = mesh.nearest(pin.rest)
                && on.iter().all(|(_, taken)| *taken != v)
            {
                on.push((i, v));
            }
        }
        let mut rig = Rig::default();
        for (mesh, on) in mesh.pieces(&on) {
            let from = rig.mesh.rest.len();
            let tris = mesh.tris.iter().map(|t| t.map(|v| v + from as u32));
            rig.mesh.tris.extend(tris);
            rig.mesh.rest.extend(&mesh.rest);
            rig.legacy.push(Part {
                vertices: from..rig.mesh.rest.len(),
                solver: (on.len() > 1).then(|| Solver::new(&mesh, &on, pins)),
                mesh,
                pins: on,
            });
        }
        rig
    }
}

/// Whether the engine moves the mesh by the pin (always by its Position).
fn pulls(pin: &Pin) -> bool {
    pin.kind.deforms() && pin.kind != PinKind::Starch
}

/// What each triangle weighs: 1, and with Starch pins `100 Amount / 3` for
/// each corner within their Extent along the mesh's edges.
fn stiffness(mesh: &Mesh, pins: &[Pin]) -> Vec<f64> {
    let mut out = vec![0.0; mesh.tris.len()];
    for pin in pins.iter().filter(|p| p.kind == PinKind::Starch) {
        let away = along_edges(mesh, pin.position);
        for (w, t) in out.iter_mut().zip(&mesh.tris) {
            let within = t.iter().filter(|v| away[**v as usize] < pin.extent);
            *w += STARCH * pin.amount * within.count() as f64 / 3.0;
        }
    }
    out.iter_mut().for_each(|w| *w = w.clamp(1.0, STIFFEST));
    out
}

/// Where a triangle's corner `o` is from the edge `i` to `j`: along it and
/// across, in its lengths.
fn beside(i: DVec2, j: DVec2, o: DVec2) -> DVec2 {
    let (e, d) = (j - i, o - i);
    DVec2::new(d.dot(e), e.perp_dot(d)) / e.length_squared().max(1e-12)
}

impl Solver {
    fn new(mesh: &Mesh, on: &[(usize, usize)], pins: &[Pin]) -> Solver {
        let n = mesh.rest.len();
        let (_, row) = along(mesh);
        let weights = stiffness(mesh, pins);
        let mut first: Vec<usize> = (0..n).collect();
        for t in &mesh.tris {
            let rows = t.map(|v| row[v as usize]);
            let low = rows.into_iter().min().unwrap_or(0);
            rows.into_iter().for_each(|r| first[r] = first[r].min(low));
        }
        let mut similar = Envelope::new(first.iter().flat_map(|f| [2 * f; 2]).collect());
        let mut rigid = Envelope::new(first);
        for (t, w) in mesh.tris.iter().zip(&weights) {
            for k in 0..3 {
                let c = [0, 1, 2].map(|i| t[(k + i) % 3] as usize);
                let [i, j, o] = c.map(|v| 2 * row[v]);
                let at = beside(mesh.rest[c[0]], mesh.rest[c[1]], mesh.rest[c[2]]);
                // `o` less its place beside the edge, across and down.
                for terms in [
                    [
                        (o, 1.0),
                        (i, at.x - 1.0),
                        (j, -at.x),
                        (i + 1, -at.y),
                        (j + 1, at.y),
                    ],
                    [
                        (o + 1, 1.0),
                        (i + 1, at.x - 1.0),
                        (j + 1, -at.x),
                        (i, at.y),
                        (j, -at.y),
                    ],
                ] {
                    for (a, x) in terms {
                        for (b, y) in terms.iter().filter(|(b, _)| *b <= a) {
                            *similar.at(a, *b) += w * x * y;
                        }
                    }
                }
                let [i, j] = [row[c[0]], row[c[1]]];
                *rigid.at(i, i) += w;
                *rigid.at(j, j) += w;
                *rigid.at(i.max(j), i.min(j)) -= w;
            }
        }
        let mut held = vec![false; n];
        on.iter().for_each(|(_, v)| held[row[*v]] = true);
        let both: Vec<bool> = held.iter().flat_map(|h| [*h; 2]).collect();
        let [a, b] = [similar.apart(&both), rigid.apart(&held)];
        Solver {
            row,
            weights,
            similar: (similar, a),
            rigid: (rigid, b),
        }
    }

    /// Where the vertices go when those in `held` are to be where it says.
    fn pose(&self, mesh: &Mesh, held: &[(usize, DVec2)]) -> Vec<DVec2> {
        let n = mesh.rest.len();
        let mut known = vec![0.0; 2 * n];
        for (v, to) in held {
            let at = 2 * self.row[*v];
            known[at..at + 2].copy_from_slice(&to.to_array());
        }
        let mut b: Vec<f64> = self.similar.0.times(&known).iter().map(|v| -v).collect();
        for (v, _) in held {
            let at = 2 * self.row[*v];
            b[at..at + 2].copy_from_slice(&known[at..at + 2]);
        }
        self.similar.1.solve(&mut b);
        let similar = |v: u32| {
            let at = 2 * self.row[v as usize];
            DVec2::new(b[at], b[at + 1])
        };
        // The right side: each edge as it rests, turned like its triangle.
        let mut sides = [0, 1].map(|axis| {
            let known: Vec<f64> = known.iter().skip(axis).step_by(2).copied().collect();
            self.rigid.0.times(&known).iter().map(|v| -v).collect()
        });
        let sides: &mut [Vec<f64>; 2] = &mut sides;
        for (t, w) in mesh.tris.iter().zip(&self.weights) {
            let rest = t.map(|v| mesh.rest[v as usize]);
            let to = t.map(similar);
            let [from, middle] = [rest, to].map(|c| (c[0] + c[1] + c[2]) / 3.0);
            let turn: DVec2 = rest
                .iter()
                .zip(&to)
                .map(|(p, q)| {
                    let (p, q) = (*p - from, *q - middle);
                    DVec2::new(p.dot(q), p.perp_dot(q))
                })
                .sum();
            let turn = turn.try_normalize().unwrap_or(DVec2::X);
            for k in 0..3 {
                let [i, j] = [k, (k + 1) % 3];
                let edge = *w * turn.rotate(rest[j] - rest[i]);
                for (side, d) in sides.iter_mut().zip(edge.to_array()) {
                    side[self.row[t[j] as usize]] += d;
                    side[self.row[t[i] as usize]] -= d;
                }
            }
        }
        for (axis, side) in sides.iter_mut().enumerate() {
            for (v, to) in held {
                side[self.row[*v]] = to[axis];
            }
            self.rigid.1.solve(side);
        }
        let row = self.row.iter();
        row.map(|r| DVec2::new(sides[0][*r], sides[1][*r]))
            .collect()
    }
}

impl Part {
    /// Where the vertices go with `pins`, the effect's.
    pub fn pose(&self, pins: &[Pin], out: &mut [DVec2]) {
        let held: Vec<(usize, DVec2)> = self
            .pins
            .iter()
            .filter_map(|(i, v)| {
                let pin = pins.get(*i)?;
                Some((*v, self.mesh.rest[*v] + pin.position - pin.rest))
            })
            .collect();
        let to = match (&self.solver, &held[..]) {
            (Some(solver), _) => solver.pose(&self.mesh, &held),
            (None, [(v, to)]) => {
                let by = *to - self.mesh.rest[*v];
                self.mesh.rest.iter().map(|p| *p + by).collect()
            }
            _ => return,
        };
        out[self.vertices.clone()].copy_from_slice(&to);
    }
}
