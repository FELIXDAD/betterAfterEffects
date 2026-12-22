//! What After Effects keeps of each mesh in a project: `fpms`, the mesh (its
//! outline, vertices in shares of the layer's longer side, triangles), and `PEdt`,
//! what the Advanced engine worked out from it: the vertices in layer pixels,
//! each pin's weights, the triangles' edges in groups with their weights.
//! All numbers are big-endian. BAE keeps both chunks as they are, one after
//! the other, so that a project from AE deforms exactly as there.

use glam::DVec2;

use super::rig::{Edge, PartData, Rig};
use super::{Mesh, Pin, PinKind};

/// A chunk of BAE's own with them: the Density and Expansion they have, which
/// AE keeps as properties.
pub const MADE: &[u8; 4] = b"made";
/// Before the vertices of a `fpms`.
const VERTICES: [u8; 4] = [0xad, 0x0b, 0xeb, 0x0a];
const SOLVER: [u8; 4] = [0x0a, 0xd0, 0xbe, 0xef];
/// More than any mesh of AE's has (1500 triangles at most).
const MOST: usize = 100_000;

/// The rig of `chunks`, as many meshes as they hold, for `pins` in a layer
/// whose longer side is `side`; `None` when they are not what the meshes were made for (a pin
/// added, removed or put elsewhere since) or the data is not such.
pub fn rig_of_ae(chunks: &[u8], pins: &[Pin], side: f64) -> Option<Rig> {
    let mut rig = Rig::default();
    let mut used = vec![false; pins.len()];
    let mut at = Reader(chunks);
    let mut mesh = None;
    while !at.0.is_empty() {
        let id = at.take(4)?;
        let size = at.count()?;
        let data = at.take(size)?;
        match id {
            b"fpms" => {
                // One without the solver's data came before.
                if let Some(m) = mesh.take() {
                    bind(&mut rig, m, pins, &mut used)?;
                }
                mesh = Some(outline_mesh(data, side)?);
            }
            b"PEdt" if data.len() > 30 => {
                let part = solver_data(data, pins, &mut used)?;
                mesh = None;
                rig.add(part);
            }
            _ => {}
        }
    }
    if let Some(m) = mesh.take() {
        bind(&mut rig, m, pins, &mut used)?;
    }
    let all_used = pins
        .iter()
        .zip(used)
        .all(|(p, used)| used || p.kind == PinKind::Overlap);
    (all_used && !rig.mesh.rest.is_empty()).then_some(rig)
}

/// The meshes in `chunks` as the Legacy engine made them; `None` for the
/// Advanced engine's.
pub fn legacy_meshes_of_ae(chunks: &[u8], side: f64) -> Option<Vec<Mesh>> {
    let mut out = vec![];
    let mut at = Reader(chunks);
    while !at.0.is_empty() {
        let id = at.take(4)?;
        let size = at.count()?;
        let data = at.take(size)?;
        match id {
            b"fpms" => out.push(outline_mesh(data, side)?),
            b"PEdt" => return None,
            _ => {}
        }
    }
    (!out.is_empty()).then_some(out)
}

/// All of them as one.
pub fn legacy_mesh_of_ae(chunks: &[u8], side: f64) -> Option<Mesh> {
    let mut out = Mesh::default();
    for mesh in legacy_meshes_of_ae(chunks, side)? {
        let from = out.rest.len() as u32;
        out.rest.extend(mesh.rest);
        let tris = mesh.tris.iter().map(|t| t.map(|v| v + from));
        out.tris.extend(tris);
    }
    (!out.tris.is_empty()).then_some(out)
}

/// The Density and Expansion the meshes in `chunks` were made with.
pub fn made_for(chunks: &[u8]) -> Option<[f64; 2]> {
    let mut at = Reader(chunks);
    while !at.0.is_empty() {
        let id = at.take(4)?;
        let size = at.count()?;
        let data = at.take(size)?;
        if id == MADE {
            return Reader(data).doubles(2)?.try_into().ok();
        }
    }
    None
}

/// The outlines AE traced (`fpol`), as polygons in layer pixels.
pub fn outlines_of_ae(data: &[u8]) -> Vec<Vec<DVec2>> {
    let mut at = Reader(data);
    let mut out = vec![];
    for _ in 0..at.count().unwrap_or(0).min(MOST) {
        // Two flags and the bounds.
        let points = at.take(18).and_then(|_| at.count());
        let Some(points) = points.and_then(|n| at.take(n.checked_mul(8)?)) else {
            break;
        };
        // Each vertex with the handles towards the next one.
        let single = |b: &[u8]| f64::from(f32::from_be_bytes([b[0], b[1], b[2], b[3]]));
        out.push(
            points
                .as_chunks::<24>()
                .0
                .iter()
                .map(|p| DVec2::new(single(p), single(&p[4..])))
                .collect(),
        );
    }
    out
}

/// A mesh without the solver's data (a project from before the Advanced
/// engine): the pins are the ones on its vertices.
fn bind(rig: &mut Rig, mesh: Mesh, pins: &[Pin], used: &mut [bool]) -> Option<()> {
    // Coarser than any of AE's: only there to say where the pins are, for AE
    // to make a mesh of (BAE's `.aep` writer).
    if mesh.tris.len() < 20 {
        return None;
    }
    let mut on = vec![];
    for (i, p) in pins.iter().enumerate() {
        if p.kind.deforms() && !used[i] {
            let vertex = mesh.rest.iter().position(|v| v.distance(p.rest) < NEAR);
            if let Some(v) = vertex {
                used[i] = true;
                on.push((i, v));
            }
        }
    }
    super::weights::bind(rig, &mesh, &on);
    Some(())
}

/// A pin is where AE had it (the file has the place in single and in double
/// precision).
const NEAR: f64 = 0.01;

fn solver_data(data: &[u8], pins: &[Pin], used: &mut [bool]) -> Option<PartData> {
    let mut r = Reader(data);
    if r.take(4)? != SOLVER || r.count()? != 2 || r.take(1)? != [1] {
        return None;
    }
    r.count()?;
    let [vertices, edges, count, groups] = [r.count()?, r.count()?, r.count()?, r.count()?];
    if [vertices, edges, count, groups].iter().any(|n| *n > MOST) || edges % 3 != 0 {
        return None;
    }
    let rest = r.points(vertices)?;
    let by_pin = r.doubles(vertices * count)?;
    let weights = (0..vertices * count)
        .map(|i| by_pin[(i % count) * vertices + i / count])
        .collect();
    let mut on = vec![];
    for place in r.points(count)? {
        let i = pins
            .iter()
            .enumerate()
            .position(|(i, p)| p.kind.deforms() && !used[i] && p.rest.distance(place) < NEAR)?;
        used[i] = true;
        on.push((i, place));
    }
    let ends: Vec<[usize; 2]> = (0..edges)
        .map(|_| Some([r.count()?, r.count()?]))
        .collect::<Option<_>>()?;
    if ends.iter().flatten().any(|v| *v >= vertices) {
        return None;
    }
    let edges: Vec<Edge> = ends
        .into_iter()
        .zip(r.doubles(edges)?)
        .map(|(ends, weight)| Edge { ends, weight })
        .collect();
    let tris = edges
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| {
            let [a, b] = t[0].ends;
            let c = t[1].ends.into_iter().find(|v| *v != a && *v != b)?;
            Some([a, b, c].map(|v| v as u32))
        })
        .collect::<Option<_>>()?;
    let bounds: Vec<usize> = (0..=groups).map(|_| r.count()).collect::<Option<_>>()?;
    let groups = bounds
        .windows(2)
        .map(|w| edges.get(w[0]..w[1]).map(<[Edge]>::to_vec))
        .collect::<Option<_>>()?;
    Some(PartData {
        mesh: Mesh { rest, tris },
        pins: on,
        weights,
        groups,
    })
}

fn outline_mesh(data: &[u8], side: f64) -> Option<Mesh> {
    let start = data.windows(4).position(|w| w == VERTICES)?;
    let mut r = Reader(&data[start..]);
    r.take(9)?;
    let vertices = r.count().filter(|n| *n <= MOST)?;
    let mut rest = r.points(vertices)?;
    for p in &mut rest {
        *p *= side;
    }
    let count = r.count().filter(|n| *n <= MOST)?;
    let tris: Vec<[u32; 3]> = (0..count)
        .map(|_| Some([r.count()?, r.count()?, r.count()?].map(|v| v as u32)))
        .collect::<Option<_>>()?;
    tris.iter()
        .flatten()
        .all(|v| (*v as usize) < vertices)
        .then_some(Mesh { rest, tris })
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(taken)
    }

    fn count(&mut self) -> Option<usize> {
        Some(u32::from_be_bytes(self.take(4)?.try_into().ok()?) as usize)
    }

    fn doubles(&mut self, n: usize) -> Option<Vec<f64>> {
        let bytes = self.take(n.checked_mul(8)?)?;
        let values: Vec<f64> = bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| f64::from_be_bytes(*b))
            .collect();
        values.iter().all(|v| v.is_finite()).then_some(values)
    }

    fn points(&mut self, n: usize) -> Option<Vec<DVec2>> {
        let values = self.doubles(n.checked_mul(2)?)?;
        Some(
            values
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| DVec2::from_array(*p))
                .collect(),
        )
    }
}
