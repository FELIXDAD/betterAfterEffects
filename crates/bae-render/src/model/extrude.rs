//! Extruded text and shape layers (AE's Advanced 3D Geometry Options:
//! Extrusion Depth): the layer's filled outlines ([`crate::source::Outlines`],
//! layer pixels) turned into a closed solid, the front face on the layer's
//! plane (z = 0, facing the camera along −z), the back face `depth` pixels
//! behind it and sides along every contour. What is inside follows the fill
//! rule, as where the layer is drawn flat ([`super::area`]).

use std::sync::Arc;

use bae_model::cache_memory::{self, Kept};

use super::area::{Area, P, Rule, fill, groups, signed_area};
use super::{Material, Model, Part};
use crate::source::Outlines;

/// The solid of `outlines` extruded `depth` layer pixels with `bevel` on its
/// front and back edges (one part per fill, coloured by it). `None` when
/// nothing is filled.
pub fn extrude(outlines: &Outlines, depth: f64, bevel: Option<Bevel>) -> Option<Model> {
    let mut parts = Vec::new();
    let mut materials = Vec::new();
    for filled in &outlines.fills {
        let mut part = Part {
            material: materials.len(),
            ..Part::default()
        };
        for group in groups(&filled.contours) {
            let contours: Vec<&[P]> = (group.iter())
                .map(|&i| filled.contours[i].as_slice())
                .collect();
            let area = fill(&contours, Rule::NonZero);
            if area.in_rows {
                let points = area.points.len();
                tracing::warn!(points, "an extruded outline is filled in rows");
            }
            add_solid(&mut part, &area, depth, bevel);
        }
        if part.indices.is_empty() {
            continue;
        }
        part.face_outwards();
        let [r, g, b, a] = filled.color;
        materials.push(Material {
            base_color: [srgb(r), srgb(g), srgb(b), a],
            roughness: 0.6,
            double_sided: true,
            ..Material::default()
        });
        parts.push(part);
    }
    (!parts.is_empty()).then(|| Model {
        parts,
        materials,
        textures: Vec::new(),
        bounds_cache: Default::default(),
        centre: [0.0; 3],
        size: 1.0,
        cameras: Vec::new(),
        lights: Vec::new(),
        motion: None,
        left_out: Default::default(),
        top: None,
        placement: None,
    })
}

/// Solids by their content, with their place in the count of all caches.
type Solids = std::sync::Mutex<Vec<(u64, Arc<Model>, Kept)>>;

fn solids() -> &'static Solids {
    static CACHE: std::sync::OnceLock<Solids> = std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// Empties the shared solids (Edit > Purge > All 3D Cache); returns how many
/// there were.
pub(super) fn purge() -> usize {
    std::mem::take(&mut *solids().lock().unwrap()).len()
}

/// The size of the shared solids in bytes (AE's 3D cache size).
pub(super) fn bytes() -> u64 {
    solids()
        .lock()
        .unwrap()
        .iter()
        .map(|(_, m, _)| m.byte_size())
        .sum()
}

/// Shared extruded solids, by the content they come from (text animates;
/// the newest few are kept, fewer of large ones).
pub fn cached(key: u64, make: impl FnOnce() -> Option<Model>) -> Option<Arc<Model>> {
    const KEPT: usize = 32;
    let cache = solids();
    if let Some(hit) = cache
        .lock()
        .unwrap()
        .iter_mut()
        .find(|(k, ..)| *k == key)
        .map(|(_, m, kept)| {
            kept.touch();
            m.clone()
        })
    {
        return Some(hit);
    }
    let model = Arc::new(make()?);
    let mut cache = cache.lock().unwrap();
    if cache.len() >= KEPT {
        cache.remove(0);
    }
    let bytes = model.byte_size();
    while !cache_memory::fits(bytes)
        && let Some(old) = cache.iter().position(|(.., kept)| kept.is_old())
    {
        cache.remove(old);
    }
    cache.push((key, model.clone(), Kept::new(bytes)));
    Some(model)
}

fn srgb(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// AE's bevel of extruded text and shapes (Geometry Options).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bevel {
    pub style: BevelStyle,
    /// Layer pixels (at most half the extrusion).
    pub depth: f64,
    /// Holes' bevels, a share of `depth` (Hole Bevel Depth, 0–1).
    pub hole_scale: f64,
    /// Bevel Direction Inward (into the outline) rather than Outward.
    pub inward: bool,
}

/// AE's Bevel Style (None is no bevel).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BevelStyle {
    Angular,
    Concave,
    Convex,
}

/// `c` moved `d` pixels into its solid side (a positive-area outer
/// shrinks, a negative-area hole grows); mitred corners, limited at sharp
/// ones.
fn offset(c: &[P], d: f64) -> Vec<P> {
    if d == 0.0 {
        return c.to_vec();
    }
    let n = c.len();
    let inward = |a: P, b: P| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dy * dy).sqrt().max(1e-12);
        [-dy / len, dx / len]
    };
    (0..n)
        .map(|i| {
            let (p, a, b) = (c[(i + n - 1) % n], c[i], c[(i + 1) % n]);
            let (n1, n2) = (inward(p, a), inward(a, b));
            let m = [n1[0] + n2[0], n1[1] + n2[1]];
            let len = (m[0] * m[0] + m[1] * m[1]).sqrt();
            let m = if len < 1e-9 {
                n2
            } else {
                [m[0] / len, m[1] / len]
            };
            let k = d / (m[0] * n1[0] + m[1] * n1[1]).max(0.3);
            [a[0] + m[0] * k, a[1] + m[1] * k]
        })
        .collect()
}

/// The bevel's cross-section from the face's edge to the side wall:
/// (inset into the outline, depth behind the face), both 0–1 of the bevel
/// depth.
fn profile(style: BevelStyle) -> Vec<(f64, f64)> {
    let steps = if style == BevelStyle::Angular { 1 } else { 6 };
    (0..=steps)
        .map(|k| {
            let t = k as f64 / steps as f64;
            let a = t * std::f64::consts::FRAC_PI_2;
            match style {
                BevelStyle::Angular => (1.0 - t, t),
                // Rounded: a quarter circle around (1, 1), bulging toward
                // the corner it replaces.
                BevelStyle::Convex => (1.0 - a.sin(), 1.0 - a.cos()),
                // Carved: a quarter circle around the corner.
                BevelStyle::Concave => (a.cos(), a.sin()),
            }
        })
        .collect()
}

/// The front and back faces, bevels and sides of `area`.
fn add_solid(part: &mut Part, area: &Area, depth: f64, bevel: Option<Bevel>) {
    let push = |part: &mut Part, p: [f64; 3], n: [f32; 3]| {
        part.positions.push(p.map(|v| v as f32));
        part.normals.push(n);
        part.uvs.push([0.0; 2]);
        part.positions.len() as u32 - 1
    };
    let bevel = bevel.filter(|b| b.depth > 0.0 && depth > 0.0);
    let b = bevel.map_or(0.0, |b| b.depth.min(depth / 2.0));
    let steps = bevel.map_or(vec![(0.0, 0.0)], |b| profile(b.style));
    let inward = bevel.is_some_and(|b| b.inward);
    let holes = bevel.map_or(1.0, |b| b.hole_scale.clamp(0.0, 1.0));
    let contours: Vec<(Vec<P>, f64)> = (area.contours.iter())
        .map(|c| c.iter().map(|&i| area.points[i as usize]).collect())
        .map(|c: Vec<P>| {
            let scale = if signed_area(&c) > 0.0 { 1.0 } else { holes };
            (c, scale)
        })
        .collect();
    // An inward bevel's face is what it leaves of the area.
    let edges = |b: f64| -> Vec<Vec<P>> {
        (contours.iter())
            .map(|(c, scale)| offset(c, steps[0].0 * b * scale))
            .collect()
    };
    // Not so deep that the two sides of a stroke pass each other and what is between them
    // turns over (at a small round corner the edge only makes a knot).
    let fits = |b: f64| {
        let mut edges = edges(b);
        edges.iter_mut().for_each(|c| c.reverse());
        let over = fill(&edges, Rule::Positive);
        let size = |c: &Vec<u32>| {
            let c: Vec<P> = c.iter().map(|&i| over.points[i as usize]).collect();
            signed_area(&c)
        };
        (over.contours.iter()).all(|c| size(c) <= b * b / 4.0)
    };
    let (mut b, mut inner) = (b, None);
    if inward {
        if !fits(b) {
            let (mut low, mut high) = (0.0, b);
            for _ in 0..4 {
                let middle = (low + high) / 2.0;
                if fits(middle) {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            // (Knots were let through: a little less, so that a face stays between the sides.)
            b = low * 0.9;
        }
        inner = Some(fill(&edges(b), Rule::Positive));
    }
    // Each contour's rings, from the face's edge to the side wall: the
    // contour offset by the profile's inset (Outward bevels grow past the
    // outline, as After Effects') and that far behind the face.
    let rings: Vec<Vec<(Vec<P>, f64)>> = (contours.iter())
        .map(|(c, scale)| {
            (steps.iter())
                .map(|&(inset, z)| {
                    let d = if inward { inset } else { inset - 1.0 } * b * scale;
                    (offset(c, d), z * b * scale)
                })
                .collect()
        })
        .collect();
    let face = inner.as_ref().unwrap_or(area);
    for (zz, nz, flip) in [(0.0, -1.0f32, false), (depth, 1.0, true)] {
        let base = part.positions.len() as u32;
        for p in &face.points {
            push(part, [p[0], p[1], zz], [0.0, 0.0, nz]);
        }
        for t in &face.triangles {
            let [a, b, c] = t.map(|i| base + i);
            if flip {
                part.indices.extend([a, c, b]);
            } else {
                part.indices.extend([a, b, c]);
            }
        }
    }
    if depth <= 0.0 {
        return;
    }
    // Strips between consecutive rings (front bevel, side, back bevel),
    // flat-shaded, facing out of the solid.
    let quad = |part: &mut Part, a0: P, b0: P, z0: f64, a1: P, b1: P, z1: f64| {
        let (dx, dy) = (b0[0] - a0[0], b0[1] - a0[1]);
        let e = [b0[0] - a0[0], b0[1] - a0[1], 0.0];
        let f = [a1[0] - a0[0], a1[1] - a0[1], z1 - z0];
        let mut nrm = [
            e[1] * f[2] - e[2] * f[1],
            e[2] * f[0] - e[0] * f[2],
            e[0] * f[1] - e[1] * f[0],
        ];
        if nrm[0] * dy - nrm[1] * dx < 0.0 {
            nrm = nrm.map(|v| -v);
        }
        let len = (nrm[0] * nrm[0] + nrm[1] * nrm[1] + nrm[2] * nrm[2]).sqrt();
        if len < 1e-12 {
            return;
        }
        let nrm = nrm.map(|v| (v / len) as f32);
        let v = [
            push(part, [a0[0], a0[1], z0], nrm),
            push(part, [b0[0], b0[1], z0], nrm),
            push(part, [b1[0], b1[1], z1], nrm),
            push(part, [a1[0], a1[1], z1], nrm),
        ];
        part.indices.extend([v[0], v[2], v[1], v[0], v[3], v[2]]);
    };
    for contour_rings in &rings {
        // Front bevel, the side, the back bevel (mirrored).
        let mut chain: Vec<(&[P], f64)> = contour_rings
            .iter()
            .map(|(r, z)| (r.as_slice(), *z))
            .collect();
        chain.extend(
            contour_rings
                .iter()
                .rev()
                .map(|(r, z)| (r.as_slice(), depth - *z)),
        );
        for w in chain.windows(2) {
            let ((r0, z0), (r1, z1)) = (w[0], w[1]);
            if (z1 - z0).abs() < 1e-9 && r0 == r1 {
                continue;
            }
            let n = r0.len();
            for i in 0..n {
                let j = (i + 1) % n;
                quad(part, r0[i], r0[j], z0, r1[i], r1[j], z1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::OutlineFill;

    #[test]
    fn extruded_solids_have_faces_and_sides() {
        let outlines = Outlines {
            fills: vec![OutlineFill {
                color: [1.0, 0.0, 0.0, 1.0],
                contours: vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]],
            }],
        };
        let model = extrude(&outlines, 5.0, None).unwrap();
        let part = &model.parts[0];
        // 2 faces of 2 triangles and 4 sides of 2.
        assert_eq!(part.indices.len() / 3, 12);
        assert_eq!(part.inside_out(), 0, "faces look outwards");
        let zs: Vec<f32> = part.positions.iter().map(|p| p[2]).collect();
        assert!(zs.contains(&0.0) && zs.contains(&5.0));
        assert_eq!(model.materials[0].base_color[0], 1.0);
    }

    #[test]
    fn bevels_cut_the_edges() {
        let outlines = Outlines {
            fills: vec![OutlineFill {
                color: [1.0; 4],
                contours: vec![vec![[0.0, 0.0], [40.0, 0.0], [40.0, 40.0], [0.0, 40.0]]],
            }],
        };
        let bevel = |style, inward| Bevel {
            style,
            depth: 4.0,
            hole_scale: 1.0,
            inward,
        };
        let face_xs = |m: &Model| -> (f32, f32) {
            m.parts[0]
                .positions
                .iter()
                .zip(&m.parts[0].normals)
                .filter(|(p, n)| p[2] == 0.0 && n[2] == -1.0)
                .fold((f32::MAX, f32::MIN), |(lo, hi), (p, _)| {
                    (lo.min(p[0]), hi.max(p[0]))
                })
        };
        // Inward: the face shrinks by the bevel depth; the side starts behind it.
        let angular = extrude(&outlines, 20.0, Some(bevel(BevelStyle::Angular, true))).unwrap();
        assert_eq!(face_xs(&angular), (4.0, 36.0));
        let plain = extrude(&outlines, 20.0, None).unwrap();
        // Faces 2 + 2, sides 4 × 2; an angular bevel adds 2 × 4 quads.
        assert_eq!(plain.parts[0].indices.len() / 3, 12);
        assert_eq!(angular.parts[0].indices.len() / 3, 12 + 16);
        // Outward: the face keeps the outline, the bevel grows past it.
        let out = extrude(&outlines, 20.0, Some(bevel(BevelStyle::Convex, false))).unwrap();
        assert_eq!(face_xs(&out), (0.0, 40.0));
        let xs = out.parts[0].positions.iter().map(|p| p[0]);
        assert!(xs.fold(f32::MAX, f32::min) < -3.9);
        // Curved bevels take several steps.
        let concave = extrude(&outlines, 20.0, Some(bevel(BevelStyle::Concave, true))).unwrap();
        assert!(concave.parts[0].indices.len() > angular.parts[0].indices.len());
    }

    /// A bevel into strokes thinner than two of it stays inside the outline, and leaves a face.
    #[test]
    fn inward_bevels_stop_at_the_middle_of_a_stroke() {
        // 十 of two strokes 6 wide that cross.
        let outlines = Outlines {
            fills: vec![OutlineFill {
                color: [1.0; 4],
                contours: vec![
                    vec![[0.0, 27.0], [60.0, 27.0], [60.0, 33.0], [0.0, 33.0]],
                    vec![[27.0, 0.0], [33.0, 0.0], [33.0, 60.0], [27.0, 60.0]],
                ],
            }],
        };
        for style in [BevelStyle::Angular, BevelStyle::Concave, BevelStyle::Convex] {
            let bevel = Bevel {
                style,
                depth: 5.0,
                hole_scale: 1.0,
                inward: true,
            };
            let model = extrude(&outlines, 20.0, Some(bevel)).unwrap();
            let part = &model.parts[0];
            let on = |v: f32| (27.0..=33.0).contains(&v);
            assert!(part.positions.iter().all(|p| on(p[0]) || on(p[1])));
            let front = |p: &&[f32; 3]| p[2] == 0.0;
            assert!(part.positions.iter().filter(front).count() >= 12);
            assert_eq!(part.inside_out(), 0);
        }
    }
}
