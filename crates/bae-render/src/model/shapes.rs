//! AE 26's parametric mesh layers (Layer > New > 3D Shape): cube, sphere,
//! plane, torus, cone and cylinder generated from their Mesh Options, in the
//! layer's space (comp pixels, AE's axes: x right, y down, z away from the
//! viewer), centred on the layer's origin. As AE 26.2 draws them: the plane
//! faces the camera (Width across, Length down); the other round shapes turn
//! about the y axis, the cone's apex (Top Radius) up.

use std::f64::consts::TAU;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use bae_anim::MeshState;

use super::{Material, Model, Part};

/// Feeds the shape's parameters to `h` (render cache keys).
pub fn hash_shape(m: &MeshState, h: &mut impl Hasher) {
    m.shape.hash(h);
    for v in [
        m.width,
        m.height,
        m.depth,
        m.length,
        m.radius,
        m.sides,
        m.ring_radius,
        m.pipe_radius,
        m.ring_sides,
        m.pipe_sides,
        m.top_radius,
        m.bottom_radius,
    ] {
        v.to_bits().hash(h);
    }
    (m.top_cap, m.bottom_cap).hash(h);
    m.base_color.map(f64::to_bits).hash(h);
}

/// The solid of `m`, shared while its parameters stay the same (the newest
/// few are kept, so animated parameters do not pile up).
pub fn cached(m: &MeshState) -> Option<Arc<Model>> {
    let mut h = rustc_hash::FxHasher::default();
    hash_shape(m, &mut h);
    // Shares the extruded solids' small cache (distinct keys).
    super::extrude::cached(h.finish() ^ 0x6d65_7368, || mesh(m))
}

/// Sides of a round shape: AE's Sides, at least 3.
fn sides(v: f64) -> usize {
    (v.round() as usize).clamp(3, 512)
}

/// The solid of `m` (`None` when it has no size).
pub fn mesh(m: &MeshState) -> Option<Model> {
    let mut part = Part::default();
    match m.shape.as_str() {
        "sphere" => sphere(&mut part, m.radius, sides(m.sides)),
        "plane" => plane(&mut part, m.width, m.length),
        "torus" => torus(
            &mut part,
            m.ring_radius,
            m.pipe_radius,
            sides(m.ring_sides),
            sides(m.pipe_sides),
        ),
        "cone" => cone(
            &mut part,
            m.top_radius,
            m.bottom_radius,
            m.height,
            sides(m.sides),
            (m.top_cap, m.bottom_cap),
        ),
        "cylinder" => cone(
            &mut part,
            m.radius,
            m.radius,
            m.height,
            sides(m.sides),
            (m.top_cap, m.bottom_cap),
        ),
        _ => cube(&mut part, m.width, m.height, m.depth),
    }
    if part.indices.is_empty() {
        return None;
    }
    let [r, g, b, a] = m.base_color.map(|c| c as f32);
    Some(Model {
        parts: vec![part],
        // AE 26's default material: Roughness 30, Metallic 30.
        materials: vec![Material {
            base_color: [srgb(r), srgb(g), srgb(b), a],
            metallic: 0.3,
            roughness: 0.3,
            double_sided: true,
            ..Material::default()
        }],
        textures: Vec::new(),
        bounds_cache: Default::default(),
        centre: [0.0; 3],
        size: 1.0,
        cameras: Vec::new(),
        lights: Vec::new(),
    })
}

fn srgb(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn vertex(part: &mut Part, p: [f64; 3], n: [f64; 3], uv: [f64; 2]) -> u32 {
    part.positions.push(p.map(|v| v as f32));
    part.normals.push(n.map(|v| v as f32));
    part.uvs.push(uv.map(|v| v as f32));
    (part.positions.len() - 1) as u32
}

/// A flat quad `a b c d` (in order around it) with normal `n`.
fn quad(part: &mut Part, corners: [[f64; 3]; 4], n: [f64; 3]) {
    let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let i: Vec<u32> = (0..4).map(|k| vertex(part, corners[k], n, uv[k])).collect();
    part.indices
        .extend_from_slice(&[i[0], i[1], i[2], i[0], i[2], i[3]]);
}

fn cube(part: &mut Part, w: f64, h: f64, d: f64) {
    if w <= 0.0 || h <= 0.0 || d <= 0.0 {
        return;
    }
    let (x, y, z) = (w / 2.0, h / 2.0, d / 2.0);
    let c = |sx: f64, sy: f64, sz: f64| [sx * x, sy * y, sz * z];
    // Front (towards the viewer, −z), back, left, right, top (−y), bottom.
    quad(
        part,
        [
            c(-1., -1., -1.),
            c(1., -1., -1.),
            c(1., 1., -1.),
            c(-1., 1., -1.),
        ],
        [0.0, 0.0, -1.0],
    );
    quad(
        part,
        [
            c(1., -1., 1.),
            c(-1., -1., 1.),
            c(-1., 1., 1.),
            c(1., 1., 1.),
        ],
        [0.0, 0.0, 1.0],
    );
    quad(
        part,
        [
            c(-1., -1., 1.),
            c(-1., -1., -1.),
            c(-1., 1., -1.),
            c(-1., 1., 1.),
        ],
        [-1.0, 0.0, 0.0],
    );
    quad(
        part,
        [
            c(1., -1., -1.),
            c(1., -1., 1.),
            c(1., 1., 1.),
            c(1., 1., -1.),
        ],
        [1.0, 0.0, 0.0],
    );
    quad(
        part,
        [
            c(-1., -1., 1.),
            c(1., -1., 1.),
            c(1., -1., -1.),
            c(-1., -1., -1.),
        ],
        [0.0, -1.0, 0.0],
    );
    quad(
        part,
        [
            c(-1., 1., -1.),
            c(1., 1., -1.),
            c(1., 1., 1.),
            c(-1., 1., 1.),
        ],
        [0.0, 1.0, 0.0],
    );
}

fn plane(part: &mut Part, w: f64, l: f64) {
    if w <= 0.0 || l <= 0.0 {
        return;
    }
    let (x, y) = (w / 2.0, l / 2.0);
    quad(
        part,
        [[-x, -y, 0.0], [x, -y, 0.0], [x, y, 0.0], [-x, y, 0.0]],
        [0.0, 0.0, -1.0],
    );
}

/// A grid of `rows + 1` × `cols + 1` vertices from `at(u, v)` → (position,
/// normal), triangulated (u around, v along).
fn grid(part: &mut Part, cols: usize, rows: usize, at: impl Fn(f64, f64) -> ([f64; 3], [f64; 3])) {
    let first = part.positions.len() as u32;
    for r in 0..=rows {
        for c in 0..=cols {
            let (u, v) = (c as f64 / cols as f64, r as f64 / rows as f64);
            let (p, n) = at(u, v);
            vertex(part, p, n, [u, v]);
        }
    }
    let w = (cols + 1) as u32;
    for r in 0..rows as u32 {
        for c in 0..cols as u32 {
            let a = first + r * w + c;
            part.indices
                .extend_from_slice(&[a, a + 1, a + w + 1, a, a + w + 1, a + w]);
        }
    }
}

fn sphere(part: &mut Part, r: f64, sides: usize) {
    if r <= 0.0 {
        return;
    }
    grid(part, sides, (sides / 2).max(2), |u, v| {
        let (theta, phi) = (u * TAU, v * std::f64::consts::PI);
        // From the top pole (−y) down.
        let n = [phi.sin() * theta.cos(), -phi.cos(), phi.sin() * theta.sin()];
        (n.map(|c| c * r), n)
    });
}

fn torus(part: &mut Part, ring: f64, pipe: f64, ring_sides: usize, pipe_sides: usize) {
    if ring <= 0.0 || pipe <= 0.0 {
        return;
    }
    grid(part, ring_sides, pipe_sides, |u, v| {
        let (a, b) = (u * TAU, v * TAU);
        let n = [b.cos() * a.cos(), b.sin(), b.cos() * a.sin()];
        let centre = [ring * a.cos(), 0.0, ring * a.sin()];
        ([0, 1, 2].map(|k| centre[k] + pipe * n[k]), n)
    });
}

/// A cone (or cylinder): `top` radius at y = −height/2, `bottom` at +height/2.
fn cone(part: &mut Part, top: f64, bottom: f64, height: f64, sides: usize, caps: (bool, bool)) {
    if height <= 0.0 || (top <= 0.0 && bottom <= 0.0) {
        return;
    }
    let half = height / 2.0;
    // The side's normal leans out by the slope.
    let slope = (bottom - top) / height;
    grid(part, sides, 1, |u, v| {
        let a = u * TAU;
        let r = top + (bottom - top) * v;
        let len = (1.0 + slope * slope).sqrt();
        let n = [a.cos() / len, -slope / len, a.sin() / len];
        ([r * a.cos(), -half + height * v, r * a.sin()], n)
    });
    for (on, r, y, ny) in [(caps.0, top, -half, -1.0), (caps.1, bottom, half, 1.0)] {
        if !on || r <= 0.0 {
            continue;
        }
        let centre = vertex(part, [0.0, y, 0.0], [0.0, ny, 0.0], [0.5, 0.5]);
        let ring: Vec<u32> = (0..=sides)
            .map(|k| {
                let a = k as f64 / sides as f64 * TAU;
                vertex(
                    part,
                    [r * a.cos(), y, r * a.sin()],
                    [0.0, ny, 0.0],
                    [0.5 + a.cos() / 2.0, 0.5 + a.sin() / 2.0],
                )
            })
            .collect();
        for k in 0..sides {
            part.indices
                .extend_from_slice(&[centre, ring[k], ring[k + 1]]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(name: &str) -> MeshState {
        MeshState {
            shape: name.to_owned(),
            width: 200.0,
            height: 200.0,
            depth: 200.0,
            length: 200.0,
            radius: 100.0,
            sides: 48.0,
            ring_radius: 100.0,
            pipe_radius: 20.0,
            ring_sides: 48.0,
            pipe_sides: 48.0,
            top_radius: 0.0,
            bottom_radius: 100.0,
            top_cap: true,
            bottom_cap: true,
            base_color: [0.8, 0.8, 0.8, 1.0],
        }
    }

    /// AE's defaults: a 200 px cube, sphere (radius 100), plane, torus (ring
    /// 100, pipe 20), cone and cylinder (radius 100, height 200), centred.
    #[test]
    fn default_shapes_have_ae_sizes() {
        let bounds = |name: &str| mesh(&shape(name)).unwrap().bounds();
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.5);
        let [lo, hi] = bounds("cube");
        assert!(near(lo, [-100.0; 3]) && near(hi, [100.0; 3]));
        let [lo, hi] = bounds("sphere");
        assert!(near(lo, [-100.0; 3]) && near(hi, [100.0; 3]));
        let [lo, hi] = bounds("plane");
        assert!(near(lo, [-100.0, -100.0, 0.0]) && near(hi, [100.0, 100.0, 0.0]));
        let [lo, hi] = bounds("torus");
        assert!(near(lo, [-120.0, -20.0, -120.0]) && near(hi, [120.0, 20.0, 120.0]));
        let [lo, hi] = bounds("cylinder");
        assert!(near(lo, [-100.0; 3]) && near(hi, [100.0; 3]));
        // The cone's apex is up (−y), its base at the bottom.
        let m = mesh(&shape("cone")).unwrap();
        let apex = m.parts[0]
            .positions
            .iter()
            .filter(|p| p[1] < -99.0)
            .all(|p| p[0].abs() < 1e-3 && p[2].abs() < 1e-3);
        assert!(apex);
        assert!(
            mesh(&MeshState {
                width: 0.0,
                ..shape("cube")
            })
            .is_none()
        );
    }
}
