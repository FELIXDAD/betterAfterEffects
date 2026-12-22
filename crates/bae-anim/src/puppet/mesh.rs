//! Binding a mesh made in BAE to its pins: each pin becomes a vertex, as in
//! AE's meshes.

use std::collections::HashMap;

use glam::DVec2;

use super::rig::edges;
use super::{Mesh, Pin, Rig, cross};

impl Rig {
    /// `mesh` bound to `pins`. A pin off the mesh takes hold of the vertex
    /// closest to it.
    pub fn new(mut mesh: Mesh, pins: &[Pin]) -> Rig {
        let mut on: Vec<(usize, usize)> = vec![];
        for (i, pin) in pins.iter().enumerate().filter(|(_, p)| p.kind.deforms()) {
            let vertex = insert(&mut mesh, pin.rest).or_else(|| {
                (0..mesh.rest.len()).min_by(|a, b| {
                    let far = |v: usize| mesh.rest[v].distance_squared(pin.rest);
                    far(*a).total_cmp(&far(*b))
                })
            });
            // Two pins in one place: the first has the vertex.
            if let Some(v) = vertex
                && on.iter().all(|(_, taken)| *taken != v)
            {
                on.push((i, v));
            }
        }
        even_out(&mut mesh);
        let mut rig = Rig::default();
        super::weights::bind(&mut rig, &mesh, &on);
        rig
    }
}

/// Makes `p` a vertex of `mesh`; `None` off it.
fn insert(mesh: &mut Mesh, p: DVec2) -> Option<usize> {
    let new = mesh.rest.len() as u32;
    let mut out = Vec::with_capacity(mesh.tris.len() + 2);
    let mut found = false;
    for t in &mesh.tris {
        let c = t.map(|v| mesh.rest[v as usize]);
        if let Some(v) = (0..3).find(|i| c[*i].distance(p) < 1e-6) {
            return Some(t[v] as usize);
        }
        let area = cross(c[0], c[1], c[2]);
        // The parts it falls into, `p` in place of each corner.
        let parts = [
            cross(p, c[1], c[2]) / area,
            cross(c[0], p, c[2]) / area,
            cross(c[0], c[1], p) / area,
        ];
        if parts.iter().any(|w| w.is_nan() || *w < -1e-9) {
            out.push(*t);
            continue;
        }
        found = true;
        // On an edge one part is empty, here and in the triangle beyond.
        out.extend((0..3).filter(|i| parts[*i] > 1e-9).map(|i| {
            let mut part = *t;
            part[i] = new;
            part
        }));
    }
    found.then(|| {
        mesh.rest.push(p);
        mesh.tris = out;
        new as usize
    })
}

/// Turns the edges between two triangles that make both of them more even
/// (Delaunay's condition), so that a pin close to an edge leaves no slivers.
fn even_out(mesh: &mut Mesh) {
    for _ in 0..20 {
        let mut across: HashMap<[u32; 2], (usize, usize, f64)> = HashMap::new();
        let mut turned = vec![false; mesh.tris.len()];
        let mut any = false;
        for i in 0..mesh.tris.len() {
            let e = edges(&mesh.rest, mesh.tris[i]);
            for (k, e) in e.iter().enumerate() {
                let t = mesh.tris[i];
                let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                let Some((j, other, weight)) =
                    across.insert([a.min(b), a.max(b)], (i, c as usize, e.weight))
                else {
                    continue;
                };
                if turned[i] || turned[j] || weight + e.weight > -1e-9 {
                    continue;
                }
                let d = other as u32;
                let at = |v: u32| mesh.rest[v as usize];
                let turn = cross(at(a), at(b), at(c)).signum();
                // Only within the two triangles' outline.
                if cross(at(c), at(a), at(d)) * turn > 1e-9
                    && cross(at(d), at(b), at(c)) * turn > 1e-9
                {
                    mesh.tris[i] = [c, a, d];
                    mesh.tris[j] = [d, b, c];
                    (turned[i], turned[j], any) = (true, true, true);
                    break;
                }
            }
        }
        if !any {
            break;
        }
    }
}
