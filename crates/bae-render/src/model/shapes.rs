//! AE 26's parametric mesh layers (Layer > New > 3D Shape): cube, sphere,
//! plane, torus, cone and cylinder generated from their Mesh Options, in the
//! layer's space (comp pixels, AE's axes: x right, y down, z away from the
//! viewer), centred on the layer's origin. As AE 26.2 draws them: the plane
//! faces the camera (Width across, Length down); the other round shapes turn
//! about the y axis, the cone's apex (Top Radius) up. Slice Start / End cut
//! the round shapes around that axis; faces meeting at more than the
//! Smoothing Angle are shaded flat.

use std::f64::consts::{PI, TAU};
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
        m.slice_start,
        m.slice_end,
        m.smoothing_angle,
        m.corner_radius,
        m.corner_sides,
        m.bevel_radius,
        m.bevel_sides,
        m.bevel_top_radius,
        m.bevel_top_sides,
        m.bevel_bottom_radius,
        m.bevel_bottom_sides,
    ] {
        v.to_bits().hash(h);
    }
    (
        m.top_cap,
        m.bottom_cap,
        m.invert_slice,
        m.slice_caps,
        m.caps,
    )
        .hash(h);
    m.base_color.map(f64::to_bits).hash(h);
    for v in [m.roughness, m.metallic, m.emission_intensity] {
        v.to_bits().hash(h);
    }
    m.emission_color.map(f64::to_bits).hash(h);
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

/// The part of the turn a round shape covers: its start and span (radians),
/// from Slice Start / Slice End (Invert Slice: the rest of the turn).
fn arc(m: &MeshState) -> Option<(f64, f64)> {
    let (s, e) = (m.slice_start, m.slice_end);
    let (start, end) = if m.invert_slice {
        (e, s + 360.0)
    } else {
        (s, e)
    };
    let span = (end - start).clamp(0.0, 360.0);
    (span > 1e-6).then(|| (start.to_radians(), span.to_radians()))
}

/// Segments of `span` (radians) for `sides` around a whole turn, at least 1.
fn segments(sides: usize, span: f64) -> usize {
    ((sides as f64 * span / TAU).round() as usize).max(1)
}

/// The solid of `m` (`None` when it has no size).
pub fn mesh(m: &MeshState) -> Option<Model> {
    let mut part = Part::default();
    // Faces `step` radians apart meet at a hard edge (Smoothing Angle).
    let hard = |step: f64| step.to_degrees() > m.smoothing_angle;
    match (m.shape.as_str(), arc(m)) {
        ("sphere", Some(turn)) => {
            let n = sides(m.sides);
            let (around, down) = (segments(n, turn.1), (n / 2).max(2));
            let flat = hard(turn.1 / around as f64) || hard(PI / down as f64);
            sphere(&mut part, m.radius, turn, (around, down), flat);
            if m.slice_caps && m.radius > 0.0 {
                // The cut faces: half discs from pole to pole.
                let outline: Vec<[f64; 2]> = (0..=down)
                    .map(|k| {
                        let phi = k as f64 / down as f64 * PI;
                        [m.radius * phi.sin(), -m.radius * phi.cos()]
                    })
                    .collect();
                slice_caps(&mut part, &outline, turn);
            }
        }
        ("plane", _) => plane(
            &mut part,
            (m.width, m.length),
            m.corner_radius,
            m.corner_sides.round().clamp(0.0, 256.0) as usize,
        ),
        ("torus", Some(turn)) => {
            let pipe = sides(m.pipe_sides);
            let around = segments(sides(m.ring_sides), turn.1);
            let flat = hard(turn.1 / around as f64) || hard(TAU / pipe as f64);
            torus(
                &mut part,
                (m.ring_radius, m.pipe_radius),
                turn,
                (around, pipe),
                flat,
            );
            if m.caps && m.ring_radius > 0.0 && m.pipe_radius > 0.0 {
                // The pipe's ends: discs around its centre line.
                let outline: Vec<[f64; 2]> = (0..pipe)
                    .map(|k| {
                        let b = k as f64 / pipe as f64 * TAU;
                        [
                            m.ring_radius + m.pipe_radius * b.cos(),
                            m.pipe_radius * b.sin(),
                        ]
                    })
                    .collect();
                slice_caps(&mut part, &outline, turn);
            }
        }
        ("cone" | "cylinder", Some(turn)) => {
            let cone_shape = m.shape == "cone";
            let (top, bottom) = if cone_shape {
                (m.top_radius, m.bottom_radius)
            } else {
                (m.radius, m.radius)
            };
            let bevel = |r: f64, n: f64| (r.max(0.0), (n.round() as usize).clamp(1, 256));
            let (top_bevel, bottom_bevel) = if cone_shape {
                (
                    bevel(m.bevel_top_radius, m.bevel_top_sides),
                    bevel(m.bevel_bottom_radius, m.bevel_bottom_sides),
                )
            } else {
                let b = bevel(m.bevel_radius, m.bevel_sides);
                (b, b)
            };
            let around = segments(sides(m.sides), turn.1);
            cone(
                &mut part,
                Profile {
                    top,
                    bottom,
                    height: m.height,
                    caps: (m.top_cap, m.bottom_cap),
                    bevels: (top_bevel, bottom_bevel),
                },
                turn,
                around,
                (hard(turn.1 / around as f64), m.slice_caps),
            );
        }
        ("sphere" | "torus" | "cone" | "cylinder", None) => {}
        _ => cube(
            &mut part,
            [m.width, m.height, m.depth],
            m.bevel_radius,
            (m.bevel_sides.round() as usize).clamp(1, 256),
        ),
    }
    if part.indices.is_empty() {
        return None;
    }
    part.face_outwards();
    let [r, g, b, a] = m.base_color.map(|c| c as f32);
    let glow = (m.emission_intensity / 100.0).max(0.0) as f32;
    let [er, eg, eb, _] = m.emission_color.map(|c| c as f32);
    Some(Model {
        parts: vec![part],
        // Material Assignment (AE 26 defaults: Roughness 30, Metallic 30).
        materials: vec![Material {
            base_color: [srgb(r), srgb(g), srgb(b), a],
            metallic: (m.metallic / 100.0).clamp(0.0, 1.0) as f32,
            roughness: (m.roughness / 100.0).clamp(0.0, 1.0) as f32,
            emissive: [srgb(er) * glow, srgb(eg) * glow, srgb(eb) * glow],
            double_sided: true,
            ..Material::default()
        }],
        textures: Vec::new(),
        bounds_cache: Default::default(),
        centre: [0.0; 3],
        size: 1.0,
        cameras: Vec::new(),
        lights: Vec::new(),
        motion: None,
        film: None,
        left_out: Default::default(),
        top: None,
        placement: None,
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

/// Adds `piece` to `part`; `flat`: every triangle gets its own vertices and
/// its face's normal (hard edges).
fn append(part: &mut Part, piece: Part, flat: bool) {
    if !flat {
        let base = part.positions.len() as u32;
        part.positions.extend(piece.positions);
        part.normals.extend(piece.normals);
        part.uvs.extend(piece.uvs);
        part.indices.extend(piece.indices.iter().map(|i| i + base));
        return;
    }
    for t in piece.indices.as_chunks::<3>().0 {
        let p = [t[0], t[1], t[2]].map(|i| piece.positions[i as usize].map(f64::from));
        let a = [0, 1, 2].map(|k| p[1][k] - p[0][k]);
        let b = [0, 1, 2].map(|k| p[2][k] - p[0][k]);
        let n = [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ];
        let len = n.iter().map(|c| c * c).sum::<f64>().sqrt();
        if len < 1e-12 {
            continue;
        }
        // Outwards, as the smooth normals point.
        let smooth = piece.normals[t[0] as usize].map(f64::from);
        let out = n.iter().zip(smooth).map(|(x, y)| x * y).sum::<f64>() >= 0.0;
        let n = n.map(|c| c / len * if out { 1.0 } else { -1.0 });
        for (k, &i) in t.iter().enumerate() {
            let uv = piece.uvs[i as usize].map(f64::from);
            let v = vertex(part, p[k], n, uv);
            part.indices.push(v);
        }
    }
}

/// A flat quad `a b c d` (in order around it) with normal `n`.
fn quad(part: &mut Part, corners: [[f64; 3]; 4], n: [f64; 3]) {
    let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let i: Vec<u32> = (0..4).map(|k| vertex(part, corners[k], n, uv[k])).collect();
    part.indices
        .extend_from_slice(&[i[0], i[1], i[2], i[0], i[2], i[3]]);
}

fn cube(part: &mut Part, [w, h, d]: [f64; 3], bevel: f64, bevel_sides: usize) {
    if w <= 0.0 || h <= 0.0 || d <= 0.0 {
        return;
    }
    let half = [w / 2.0, h / 2.0, d / 2.0];
    let r = bevel.clamp(0.0, half.iter().copied().fold(f64::MAX, f64::min));
    if r <= 0.0 {
        flat_box(part, half);
        return;
    }
    // A rounded box: each face's grid, finer in the rounded bands, pushed
    // out from the inner box by the radius (edges become quarter cylinders,
    // corners eighth spheres).
    let inner = half.map(|v| v - r);
    let coords = |axis: usize| -> Vec<f64> {
        let mut c: Vec<f64> = (0..=bevel_sides)
            .map(|k| -inner[axis] - r * (k as f64 / bevel_sides as f64 * PI / 2.0).cos())
            .collect();
        let mirrored: Vec<f64> = c.iter().rev().map(|v| -v).collect();
        if inner[axis] <= 1e-9 {
            c.pop();
        }
        c.extend(mirrored);
        c
    };
    for axis in 0..3 {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let (cu, cv) = (coords(u), coords(v));
        for sign in [-1.0, 1.0] {
            let mut piece = Part::default();
            for &b in &cv {
                for &a in &cu {
                    let mut p = [0.0; 3];
                    p[axis] = sign * half[axis];
                    p[u] = a;
                    p[v] = b;
                    let q = [0, 1, 2].map(|k| p[k].clamp(-inner[k], inner[k]));
                    let d = [0, 1, 2].map(|k| p[k] - q[k]);
                    let len = d.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-12);
                    let n = d.map(|x| x / len);
                    let at = [0, 1, 2].map(|k| q[k] + n[k] * r);
                    vertex(&mut piece, at, n, [0.0, 0.0]);
                }
            }
            let cols = cu.len() as u32;
            for j in 0..cv.len() as u32 - 1 {
                for i in 0..cols - 1 {
                    let a = j * cols + i;
                    piece.indices.extend_from_slice(&[
                        a,
                        a + 1,
                        a + cols + 1,
                        a,
                        a + cols + 1,
                        a + cols,
                    ]);
                }
            }
            append(part, piece, false);
        }
    }
}

/// A box with flat faces, `half` its half sizes.
fn flat_box(part: &mut Part, [x, y, z]: [f64; 3]) {
    let c = |sx: f64, sy: f64, sz: f64| [sx * x, sy * y, sz * z];
    // Front (towards the viewer, −z), back, left, right, top (−y), bottom.
    let faces = [
        (
            [
                c(-1., -1., -1.),
                c(1., -1., -1.),
                c(1., 1., -1.),
                c(-1., 1., -1.),
            ],
            [0.0, 0.0, -1.0],
        ),
        (
            [
                c(1., -1., 1.),
                c(-1., -1., 1.),
                c(-1., 1., 1.),
                c(1., 1., 1.),
            ],
            [0.0, 0.0, 1.0],
        ),
        (
            [
                c(-1., -1., 1.),
                c(-1., -1., -1.),
                c(-1., 1., -1.),
                c(-1., 1., 1.),
            ],
            [-1.0, 0.0, 0.0],
        ),
        (
            [
                c(1., -1., -1.),
                c(1., -1., 1.),
                c(1., 1., 1.),
                c(1., 1., -1.),
            ],
            [1.0, 0.0, 0.0],
        ),
        (
            [
                c(-1., -1., 1.),
                c(1., -1., 1.),
                c(1., -1., -1.),
                c(-1., -1., -1.),
            ],
            [0.0, -1.0, 0.0],
        ),
        (
            [
                c(-1., 1., -1.),
                c(1., 1., -1.),
                c(1., 1., 1.),
                c(-1., 1., 1.),
            ],
            [0.0, 1.0, 0.0],
        ),
    ];
    for (corners, n) in faces {
        quad(part, corners, n);
    }
}

/// The plane facing the camera, its corners rounded by `radius` in `corner`
/// segments each (AE's Corner Radius / Corner Sides).
fn plane(part: &mut Part, (w, l): (f64, f64), radius: f64, corner: usize) {
    if w <= 0.0 || l <= 0.0 {
        return;
    }
    let (x, y) = (w / 2.0, l / 2.0);
    let r = radius.clamp(0.0, x.min(y));
    let n = [0.0, 0.0, -1.0];
    if r <= 0.0 || corner == 0 {
        quad(
            part,
            [[-x, -y, 0.0], [x, -y, 0.0], [x, y, 0.0], [-x, y, 0.0]],
            n,
        );
        return;
    }
    // The outline, corner by corner (top-left, top-right, bottom-right,
    // bottom-left), each a quarter turn.
    let mut outline = Vec::new();
    for (cx, cy, from) in [
        (-x + r, -y + r, PI),
        (x - r, -y + r, 1.5 * PI),
        (x - r, y - r, 0.0),
        (-x + r, y - r, 0.5 * PI),
    ] {
        for k in 0..=corner {
            let a = from + k as f64 / corner as f64 * PI / 2.0;
            outline.push([cx + r * a.cos(), cy + r * a.sin()]);
        }
    }
    let centre = vertex(part, [0.0; 3], n, [0.5, 0.5]);
    let ring: Vec<u32> = outline
        .iter()
        .map(|&p| vertex(part, [p[0], p[1], 0.0], n, [(p[0] + x) / w, (p[1] + y) / l]))
        .collect();
    for k in 0..ring.len() {
        part.indices
            .extend_from_slice(&[centre, ring[k], ring[(k + 1) % ring.len()]]);
    }
}

/// A grid of `rows + 1` × `cols + 1` vertices from `at(u, v)` → (position,
/// normal), triangulated (u around, v along).
fn grid(cols: usize, rows: usize, at: impl Fn(f64, f64) -> ([f64; 3], [f64; 3])) -> Part {
    let mut part = Part::default();
    for r in 0..=rows {
        for c in 0..=cols {
            let (u, v) = (c as f64 / cols as f64, r as f64 / rows as f64);
            let (p, n) = at(u, v);
            vertex(&mut part, p, n, [u, v]);
        }
    }
    let w = (cols + 1) as u32;
    for r in 0..rows as u32 {
        for c in 0..cols as u32 {
            let a = r * w + c;
            part.indices
                .extend_from_slice(&[a, a + 1, a + w + 1, a, a + w + 1, a + w]);
        }
    }
    part
}

fn sphere(
    part: &mut Part,
    r: f64,
    (start, span): (f64, f64),
    (around, down): (usize, usize),
    flat: bool,
) {
    if r <= 0.0 {
        return;
    }
    let piece = grid(around, down, |u, v| {
        let (theta, phi) = (start + u * span, v * PI);
        // From the top pole (−y) down.
        let n = [phi.sin() * theta.cos(), -phi.cos(), phi.sin() * theta.sin()];
        (n.map(|c| c * r), n)
    });
    append(part, piece, flat);
}

fn torus(
    part: &mut Part,
    (ring, pipe): (f64, f64),
    (start, span): (f64, f64),
    (around, pipe_sides): (usize, usize),
    flat: bool,
) {
    if ring <= 0.0 || pipe <= 0.0 {
        return;
    }
    let piece = grid(around, pipe_sides, |u, v| {
        let (a, b) = (start + u * span, v * TAU);
        let n = [b.cos() * a.cos(), b.sin(), b.cos() * a.sin()];
        let centre = [ring * a.cos(), 0.0, ring * a.sin()];
        ([0, 1, 2].map(|k| centre[k] + pipe * n[k]), n)
    });
    append(part, piece, flat);
}

/// A cone's (or cylinder's) outline: `top` radius at y = −height/2,
/// `bottom` at +height/2, the caps that close it and the rims' bevels
/// (radius, sides).
struct Profile {
    top: f64,
    bottom: f64,
    height: f64,
    caps: (bool, bool),
    bevels: ((f64, usize), (f64, usize)),
}

/// A profile point (radius from the axis, y) and its outward normal.
#[derive(Clone, Copy, Debug)]
struct Pt {
    p: [f64; 2],
    n: [f64; 2],
}

fn unit(v: [f64; 2]) -> [f64; 2] {
    let l = (v[0] * v[0] + v[1] * v[1]).sqrt().max(1e-12);
    [v[0] / l, v[1] / l]
}

/// The corner `c` between the segments `a → c` and `c → b`, rounded by
/// `radius` in `sides` steps: the arc from the first segment to the second
/// (outward normals), and how far it cuts into each segment.
fn fillet(a: [f64; 2], c: [f64; 2], b: [f64; 2], radius: f64, sides: usize) -> Option<Vec<Pt>> {
    let (u, w) = (
        unit([c[0] - a[0], c[1] - a[1]]),
        unit([b[0] - c[0], b[1] - c[1]]),
    );
    let turn = (u[0] * w[1] - u[1] * w[0]).atan2(u[0] * w[0] + u[1] * w[1]);
    if radius <= 0.0 || turn.abs() < 1e-6 {
        return None;
    }
    let room = ((c[0] - a[0]).hypot(c[1] - a[1])).min((b[0] - c[0]).hypot(b[1] - c[1]));
    let t = (radius * (turn.abs() / 2.0).tan()).min(room * 0.999);
    let r = t / (turn.abs() / 2.0).tan();
    let p1 = [c[0] - u[0] * t, c[1] - u[1] * t];
    // The centre is inside the turn.
    let inward = if turn > 0.0 {
        [-u[1], u[0]]
    } else {
        [u[1], -u[0]]
    };
    let o = [p1[0] + inward[0] * r, p1[1] + inward[1] * r];
    let a0 = (p1[1] - o[1]).atan2(p1[0] - o[0]);
    Some(
        (0..=sides)
            .map(|k| {
                let ang = a0 + turn * k as f64 / sides as f64;
                let n = [ang.cos(), ang.sin()];
                Pt {
                    p: [o[0] + r * n[0], o[1] + r * n[1]],
                    n,
                }
            })
            .collect(),
    )
}

/// The strips of the cone's outline from the top centre down to the bottom
/// centre: each smooth inside, meeting the next at a hard edge.
fn profile_strips(pr: &Profile) -> Vec<Vec<Pt>> {
    let half = pr.height / 2.0;
    let (t0, t1, b1, b0) = (
        [0.0, -half],
        [pr.top, -half],
        [pr.bottom, half],
        [0.0, half],
    );
    let side_n = unit([pr.height, -(pr.bottom - pr.top)]);
    let top_cap = pr.caps.0 && pr.top > 0.0;
    let bottom_cap = pr.caps.1 && pr.bottom > 0.0;
    let top_round = top_cap
        .then(|| fillet(t0, t1, b1, pr.bevels.0.0, pr.bevels.0.1))
        .flatten();
    let bottom_round = bottom_cap
        .then(|| fillet(t1, b1, b0, pr.bevels.1.0, pr.bevels.1.1))
        .flatten();
    let mut strips = Vec::new();
    let side_from = top_round.as_ref().map_or(t1, |f| f.last().expect("arc").p);
    let side_to = bottom_round.as_ref().map_or(b1, |f| f[0].p);
    if top_cap {
        let rim = top_round.as_ref().map_or(t1, |f| f[0].p);
        strips.push(vec![
            Pt {
                p: t0,
                n: [0.0, -1.0],
            },
            Pt {
                p: rim,
                n: [0.0, -1.0],
            },
        ]);
    }
    strips.extend(top_round);
    strips.push(vec![
        Pt {
            p: side_from,
            n: side_n,
        },
        Pt {
            p: side_to,
            n: side_n,
        },
    ]);
    if let Some(f) = &bottom_round {
        strips.push(f.clone());
    }
    if bottom_cap {
        let rim = bottom_round
            .as_ref()
            .map_or(b1, |f| f.last().expect("arc").p);
        strips.push(vec![
            Pt {
                p: rim,
                n: [0.0, 1.0],
            },
            Pt {
                p: b0,
                n: [0.0, 1.0],
            },
        ]);
    }
    strips
}

/// Turns `strips` about the y axis over `(start, span)` in `around` steps.
fn revolve(
    part: &mut Part,
    strips: &[Vec<Pt>],
    (start, span): (f64, f64),
    around: usize,
    flat: bool,
) {
    for strip in strips.iter().filter(|s| s.len() >= 2) {
        let rows = strip.len() - 1;
        let piece = grid(around, rows, |u, v| {
            let pt = strip[((v * rows as f64).round() as usize).min(rows)];
            let a = start + u * span;
            (
                [pt.p[0] * a.cos(), pt.p[1], pt.p[0] * a.sin()],
                [pt.n[0] * a.cos(), pt.n[1], pt.n[0] * a.sin()],
            )
        });
        append(part, piece, flat);
    }
}

/// The flat faces where a slice cuts a shape turned about y: `outline` (radius,
/// y) filled at both ends of the turn, facing out of the cut.
fn slice_caps(part: &mut Part, outline: &[[f64; 2]], (start, span): (f64, f64)) {
    if span >= TAU - 1e-9 || outline.len() < 3 {
        return;
    }
    let n = outline.len() as f64;
    let centre = outline
        .iter()
        .fold([0.0; 2], |c, p| [c[0] + p[0] / n, c[1] + p[1] / n]);
    for (a, out) in [(start, -1.0), (start + span, 1.0)] {
        // The normal points away from the kept part of the turn.
        let normal = [-a.sin() * out, 0.0, a.cos() * out];
        let at = |p: [f64; 2]| [p[0] * a.cos(), p[1], p[0] * a.sin()];
        let c = vertex(part, at(centre), normal, [0.5, 0.5]);
        let ring: Vec<u32> = outline
            .iter()
            .map(|&p| vertex(part, at(p), normal, [0.0, 0.0]))
            .collect();
        for k in 0..ring.len() {
            part.indices
                .extend_from_slice(&[c, ring[k], ring[(k + 1) % ring.len()]]);
        }
    }
}

/// A cone (or cylinder) from its profile, with its slice caps.
fn cone(
    part: &mut Part,
    pr: Profile,
    turn: (f64, f64),
    around: usize,
    (flat, slice_caps_on): (bool, bool),
) {
    if pr.height <= 0.0 || (pr.top <= 0.0 && pr.bottom <= 0.0) {
        return;
    }
    let strips = profile_strips(&pr);
    revolve(part, &strips, turn, around, flat);
    if slice_caps_on {
        // The outline closed along the axis.
        let mut outline: Vec<[f64; 2]> = vec![[0.0, -pr.height / 2.0]];
        for strip in &strips {
            for pt in strip {
                if outline
                    .last()
                    .is_none_or(|l| (l[0] - pt.p[0]).hypot(l[1] - pt.p[1]) > 1e-9)
                {
                    outline.push(pt.p);
                }
            }
        }
        if outline.last().is_some_and(|l| l[0].abs() > 1e-9) {
            outline.push([0.0, pr.height / 2.0]);
        }
        slice_caps(part, &outline, turn);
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
            slice_start: 0.0,
            slice_end: 360.0,
            invert_slice: false,
            smoothing_angle: 40.0,
            slice_caps: true,
            caps: true,
            bevel_radius: 0.0,
            bevel_sides: 20.0,
            bevel_top_radius: 0.0,
            bevel_top_sides: 20.0,
            bevel_bottom_radius: 0.0,
            bevel_bottom_sides: 20.0,
            corner_radius: 1.0,
            corner_sides: 20.0,
            base_color: [0.8, 0.8, 0.8, 1.0],
            roughness: 30.0,
            metallic: 30.0,
            emission_color: [1.0; 4],
            emission_intensity: 0.0,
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

    /// Triangles run around their outer side the way glTF's do: the shader
    /// takes the side from that, and would light an inside-out shape from
    /// behind.
    #[test]
    fn every_face_looks_outwards() {
        let sliced = |name: &str| MeshState {
            slice_end: 200.0,
            bevel_radius: 10.0,
            bevel_top_radius: 10.0,
            bevel_bottom_radius: 10.0,
            top_radius: 40.0,
            ..shape(name)
        };
        let mut wrong = Vec::new();
        for name in ["cube", "sphere", "plane", "torus", "cone", "cylinder"] {
            for (kind, m) in [("plain", shape(name)), ("sliced", sliced(name))] {
                let model = mesh(&m).unwrap();
                let part = &model.parts[0];
                let inside = part.inside_out();
                if inside > 0 {
                    let all = part.indices.len() / 3;
                    wrong.push(format!("{name}, {kind}: {inside} of {all}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Bevel Options round the cube's edges and the cylinder's rims; slice
    /// caps close a sliced cylinder (faces looking out of the cut).
    #[test]
    fn bevels_and_slice_caps() {
        let corner = |m: &Model, at: [f32; 3]| {
            m.parts[0]
                .positions
                .iter()
                .any(|p| (0..3).all(|k| (p[k] - at[k]).abs() < 1e-3))
        };
        let plain = mesh(&shape("cube")).unwrap();
        assert!(corner(&plain, [100.0, 100.0, 100.0]));
        let round = mesh(&MeshState {
            bevel_radius: 20.0,
            ..shape("cube")
        })
        .unwrap();
        let [lo, hi] = round.bounds();
        assert!((hi[0] - 100.0).abs() < 1e-3 && (lo[1] + 100.0).abs() < 1e-3);
        assert!(
            !corner(&round, [100.0, 100.0, 100.0]),
            "the corner is rounded"
        );
        let can = mesh(&MeshState {
            bevel_radius: 20.0,
            ..shape("cylinder")
        })
        .unwrap();
        assert!(!corner(&can, [100.0, -100.0, 0.0]), "the rim is rounded");
        assert!(
            corner(&can, [80.0, -100.0, 0.0]),
            "the cap ends where the bevel starts"
        );
        // Sliced half way: the two cut faces, their normals along the turn.
        let half = mesh(&MeshState {
            slice_end: 180.0,
            ..shape("cylinder")
        })
        .unwrap();
        let p = &half.parts[0];
        let cut = p
            .normals
            .iter()
            .filter(|n| (n[2].abs() - 1.0).abs() < 1e-6)
            .count();
        assert!(cut > 0, "faces looking along z at 0° and 180°");
        let open = mesh(&MeshState {
            slice_end: 180.0,
            slice_caps: false,
            ..shape("cylinder")
        })
        .unwrap();
        assert!(open.parts[0].positions.len() < p.positions.len());
    }

    /// Material Assignment: AE's defaults (Roughness 30, Metallic 30, no
    /// emission) and an emitting red.
    #[test]
    fn material_assignment() {
        let m = mesh(&shape("sphere")).unwrap();
        let mat = &m.materials[0];
        assert_eq!((mat.roughness, mat.metallic), (0.3, 0.3));
        assert_eq!(mat.emissive, [0.0; 3]);
        let red = mesh(&MeshState {
            base_color: [1.0, 0.0, 0.0, 1.0],
            emission_color: [1.0, 0.0, 0.0, 1.0],
            emission_intensity: 100.0,
            ..shape("sphere")
        })
        .unwrap();
        let mat = &red.materials[0];
        assert_eq!(mat.base_color, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(mat.emissive, [1.0, 0.0, 0.0]);
    }

    /// Slice Start / End keep part of the turn (Invert Slice the rest);
    /// fewer sides than the Smoothing Angle allows shade flat; the plane's
    /// corners round.
    #[test]
    fn slices_smoothing_and_corners() {
        let half = mesh(&MeshState {
            slice_end: 180.0,
            ..shape("cylinder")
        })
        .unwrap()
        .bounds();
        // 0°–180° from +x through +z: nothing on the near (−z) side.
        assert!(half[0][2] > -1e-3, "{half:?}");
        let rest = mesh(&MeshState {
            slice_end: 180.0,
            invert_slice: true,
            ..shape("cylinder")
        })
        .unwrap()
        .bounds();
        assert!(rest[1][2] < 1e-3, "{rest:?}");
        // Six sides (60° apart) are past 40°: flat, each face its own normals.
        let hex = mesh(&MeshState {
            sides: 6.0,
            top_cap: false,
            bottom_cap: false,
            ..shape("cylinder")
        })
        .unwrap();
        let p = &hex.parts[0];
        assert_eq!(p.positions.len(), p.indices.len(), "unshared vertices");
        let round = mesh(&shape("cylinder")).unwrap();
        assert!(round.parts[0].positions.len() < round.parts[0].indices.len());
        // A 40-pixel corner radius: the plane's corner point is cut off.
        let plane = mesh(&MeshState {
            corner_radius: 40.0,
            ..shape("plane")
        })
        .unwrap();
        assert!(
            !plane.parts[0]
                .positions
                .iter()
                .any(|q| (q[0] - 100.0).abs() < 1e-3 && (q[1] - 100.0).abs() < 1e-3)
        );
    }
}
