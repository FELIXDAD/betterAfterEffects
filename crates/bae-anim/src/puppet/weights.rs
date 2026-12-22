//! How far each pin's pull reaches over a mesh, for meshes AE did not bind:
//! bounded biharmonic weights, 1 at the pin and 0 at the others, as smooth as
//! can be in between and never outside 0 to 1. With Voronoi vertex areas they
//! are After Effects' own to four digits on its meshes.

use super::envelope::{Envelope, along};
use super::rig::{Edge, PartData, Rig, edges};
use super::{Mesh, cross};

/// Adds `mesh` with the pins `on` it (by their place among the effect's pins,
/// and the vertex each is on) to `rig`.
pub(super) fn bind(rig: &mut Rig, mesh: &Mesh, on: &[(usize, usize)]) {
    for (own, pins) in mesh.pieces(on) {
        rig.add(part_of(own, &pins));
    }
}

fn part_of(mesh: Mesh, on: &[(usize, usize)]) -> PartData {
    let all: Vec<[Edge; 3]> = mesh.tris.iter().map(|t| edges(&mesh.rest, *t)).collect();
    let weights = match on.len() {
        0 => vec![],
        1 => vec![1.0; mesh.rest.len()],
        _ => weights(&mesh, &all, on),
    };
    let groups = groups(&mesh, &weights, on)
        .into_iter()
        .map(|tris| tris.into_iter().flat_map(|t| all[t]).collect())
        .collect();
    PartData {
        pins: on.iter().map(|(i, v)| (*i, mesh.rest[*v])).collect(),
        mesh,
        weights,
        groups,
    }
}

/// A vertex's share of its triangles: what lies closer to it than to the
/// others (of an obtuse triangle half at the blunt corner, a quarter at each
/// other one).
fn areas(mesh: &Mesh, edges: &[[Edge; 3]]) -> Vec<f64> {
    let mut out = vec![0.0; mesh.rest.len()];
    for (t, e) in mesh.tris.iter().zip(edges) {
        let area = cross(
            mesh.rest[t[0] as usize],
            mesh.rest[t[1] as usize],
            mesh.rest[t[2] as usize],
        )
        .abs()
            / 2.0;
        if let Some(blunt) = e.iter().position(|e| e.weight < 0.0) {
            // Edge i is across from corner i + 2.
            for (i, v) in t.iter().enumerate() {
                out[*v as usize] += area / if i == (blunt + 2) % 3 { 2.0 } else { 4.0 };
            }
        } else {
            for e in e {
                let [a, b] = e.ends;
                let share = e.weight * mesh.rest[a].distance_squared(mesh.rest[b]) / 4.0;
                out[a] += share;
                out[b] += share;
            }
        }
    }
    out
}

/// Per vertex the weights of the pins `on` it, which add up to 1.
fn weights(mesh: &Mesh, edges: &[[Edge; 3]], on: &[(usize, usize)]) -> Vec<f64> {
    let n = mesh.rest.len();
    let (order, row) = along(mesh);
    // The Laplacian: by row, its entries.
    let mut laplacian: Vec<Vec<(usize, f64)>> = vec![vec![]; n];
    let mut add = |a: usize, b: usize, w: f64| match laplacian[a].iter_mut().find(|e| e.0 == b) {
        Some(e) => e.1 += w,
        None => laplacian[a].push((b, w)),
    };
    for e in edges.iter().flatten() {
        let [a, b] = e.ends.map(|v| row[v]);
        add(a, a, e.weight);
        add(b, b, e.weight);
        add(a, b, -e.weight);
        add(b, a, -e.weight);
    }
    let area = areas(mesh, edges);
    // How bent a field over the mesh is: L M^-1 L.
    let mut first = (0..n).collect::<Vec<usize>>();
    for l in &laplacian {
        let low = l.iter().map(|e| e.0).min().unwrap_or(0);
        for (a, _) in l {
            first[*a] = first[*a].min(low);
        }
    }
    let mut bent = Envelope::new(first);
    for (i, l) in laplacian.iter().enumerate() {
        let m = area[order[i]].max(1e-12);
        for (a, x) in l {
            for (b, y) in l {
                if b <= a {
                    *bent.at(*a, *b) += x * y / m;
                }
            }
        }
    }
    let pins: Vec<usize> = on.iter().map(|(_, v)| row[*v]).collect();
    let mut out = vec![0.0; n * on.len()];
    for (j, _) in on.iter().enumerate() {
        let w = bounded(&bent, &pins, j);
        for (i, w) in w.into_iter().enumerate() {
            out[order[i] * on.len() + j] = w;
        }
    }
    for row in out.chunks_mut(on.len()) {
        let sum: f64 = row.iter().sum();
        if sum > 1e-9 {
            row.iter_mut().for_each(|w| *w /= sum);
        } else {
            row.fill(1.0 / on.len() as f64);
        }
    }
    out
}

/// The least bent field that is 1 at pin `own` of `pins`, 0 at the others and
/// between them everywhere: a value that would go over is held at the bound
/// for as long as it presses against it.
fn bounded(bent: &Envelope, pins: &[usize], own: usize) -> Vec<f64> {
    let n = bent.len();
    let mut held: Vec<Option<f64>> = vec![None; n];
    for (j, p) in pins.iter().enumerate() {
        held[*p] = Some(if j == own { 1.0 } else { 0.0 });
    }
    let mut w = vec![0.0; n];
    for _ in 0..40 {
        w = bent.solve_with(&held);
        let mut changed = false;
        let press = bent.times(&w);
        for i in (0..n).filter(|i| !pins.contains(i)) {
            let scale = bent.diagonal(i) * 1e-9;
            match held[i] {
                None if w[i] < -1e-9 => held[i] = Some(0.0),
                None if w[i] > 1.0 + 1e-9 => held[i] = Some(1.0),
                Some(0.0) if press[i] < -scale => held[i] = None,
                Some(1.0) if press[i] > scale => held[i] = None,
                _ => continue,
            }
            changed = true;
        }
        if !changed {
            break;
        }
    }
    w.iter_mut().for_each(|w| *w = w.clamp(0.0, 1.0));
    w
}

/// The triangles that turn together: those with similar weights, two groups
/// for each pin (one pin: all), gathered around the pins and the vertices
/// farthest from them in what they follow.
fn groups(mesh: &Mesh, weights: &[f64], on: &[(usize, usize)]) -> Vec<Vec<usize>> {
    let n = on.len();
    if n < 2 {
        return vec![(0..mesh.tris.len()).collect(); n];
    }
    let apart =
        |a: &[f64], b: &[f64]| -> f64 { a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum() };
    let vertices: Vec<&[f64]> = weights.chunks(n).collect();
    let mut centres: Vec<Vec<f64>> = (0..n)
        .map(|j| (0..n).map(|i| f64::from(u8::from(i == j))).collect())
        .collect();
    while centres.len() < 2 * n {
        let near = |v: &&&[f64]| {
            centres
                .iter()
                .map(|c| apart(v, c))
                .fold(f64::INFINITY, f64::min)
        };
        let farthest = vertices
            .iter()
            .max_by(|a, b| near(a).total_cmp(&near(b)))
            .expect("a mesh has vertices");
        centres.push(farthest.to_vec());
    }
    let nearest = |v: &[f64], centres: &[Vec<f64>]| {
        (0..centres.len())
            .min_by(|a, b| apart(v, &centres[*a]).total_cmp(&apart(v, &centres[*b])))
            .expect("centres")
    };
    for _ in 0..10 {
        let mut sums = vec![(vec![0.0; n], 0.0); centres.len()];
        for v in &vertices {
            let (sum, count) = &mut sums[nearest(v, &centres)];
            sum.iter_mut().zip(*v).for_each(|(s, v)| *s += v);
            *count += 1.0;
        }
        for (centre, (sum, count)) in centres.iter_mut().zip(sums) {
            if count > 0.0 {
                *centre = sum.iter().map(|s| s / count).collect();
            }
        }
    }
    let mut out = vec![vec![]; centres.len()];
    for (i, t) in mesh.tris.iter().enumerate() {
        let mean: Vec<f64> = (0..n)
            .map(|j| t.iter().map(|v| vertices[*v as usize][j]).sum::<f64>() / 3.0)
            .collect();
        out[nearest(&mean, &centres)].push(i);
    }
    out.retain(|g| !g.is_empty());
    out
}
