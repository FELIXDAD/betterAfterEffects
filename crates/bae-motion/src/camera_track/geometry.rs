//! What two frames, one camera or one point say by themselves.
use super::{
    Pose,
    bundle::{self, Free, Zoom},
    math,
};
use bae_anim::glam::{DMat3, DQuat, DVec2, DVec3};

/// Where two frames saw a track, in pixels from the middle.
pub(super) type Pair = (DVec2, DVec2);

/// `N` different indices below `len`.
fn sample<const N: usize>(len: usize, state: &mut u32) -> [usize; N] {
    let mut indices = [0; N];
    for i in 0..N {
        loop {
            *state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            let index = ((*state as u64 * len as u64) >> 32) as usize;
            if !indices[..i].contains(&index) {
                indices[i] = index;
                break;
            }
        }
    }
    indices
}

/// Nearly collinear or tightly clustered tracks leave a camera's turns open.
pub(super) fn spread(pairs: &[Pair], long: f64) -> bool {
    let mean = pairs.iter().map(|(a, _)| *a).sum::<DVec2>() / pairs.len() as f64;
    let mut sum = DVec3::ZERO;
    for (a, _) in pairs {
        let d = *a - mean;
        sum += DVec3::new(d.x * d.x, d.y * d.y, d.x * d.y);
    }
    let variance = (sum.x + sum.y - (sum.x - sum.y).hypot(2. * sum.z)) * 0.5 / pairs.len() as f64;
    variance > (long * 0.008).powi(2)
}

/// The turn that takes the first frame's directions to the second's, and the
/// mean distance left, no pair counting more than five times `slack`. With
/// `each`, the second frame may have been zoomed.
pub(super) fn turned(pairs: &[Pair], zoom: f64, slack: f64, each: bool) -> (DQuat, f64) {
    // H K1 is proportional to K2 R. Row lengths cancel the rotation even when
    // a zoom is accompanied by a pan.
    let ratio = if each {
        fit_homography(pairs, zoom).map_or(1., |h| {
            let rows = h.transpose();
            ((rows.x_axis.length() + rows.y_axis.length()) / (2. * rows.z_axis.length()))
                .clamp(0.2, 5.)
        })
    } else {
        1.
    };
    let mut turn = DQuat::IDENTITY;
    let off = |turn: DQuat, (a, b): Pair| {
        let p = turn * a.extend(zoom);
        if p.z > 0. {
            (p.truncate() * (zoom * ratio / p.z)).distance(b)
        } else {
            f64::INFINITY
        }
    };
    let mut scale = f64::INFINITY;
    for _ in 0..4 {
        let mut m = DMat3::ZERO;
        for &(a, b) in pairs {
            let e = if scale.is_finite() {
                off(turn, (a, b)) / scale
            } else {
                0.
            };
            let x = a.extend(zoom).normalize() / (1. + e * e);
            let y = b.extend(zoom * ratio).normalize();
            m += DMat3::from_cols(y * x.x, y * x.y, y * x.z);
        }
        let Some((u, _, v)) = math::svd(m) else {
            break;
        };
        turn = DQuat::from_mat3(&(u * v.transpose()));
        scale = (2. * super::shot::median(pairs.iter().map(|&p| off(turn, p)))).max(0.3 * slack);
    }
    let sum: f64 = pairs.iter().map(|&p| off(turn, p).min(5. * slack)).sum();
    (turn, sum / pairs.len() as f64)
}

/// Maps the first frame's pixels to the second's, both in units of `scale`.
fn fit_homography(points: &[Pair], scale: f64) -> Option<DMat3> {
    let mut lhs = [[0.; 8]; 8];
    let mut rhs = [0.; 8];
    for &(a, b) in points {
        let [x, y] = (a / scale).to_array();
        let [u, v] = (b / scale).to_array();
        for (row, t) in [
            ([x, y, 1., 0., 0., 0., -x * u, -y * u], u),
            ([0., 0., 0., x, y, 1., -x * v, -y * v], v),
        ] {
            for i in 0..8 {
                rhs[i] += row[i] * t;
                for j in 0..8 {
                    lhs[i][j] += row[i] * row[j];
                }
            }
        }
    }
    let [a, b, c, d, e, f, g, h] = math::linear(lhs, rhs)?;
    Some(DMat3::from_cols_array(&[a, d, g, b, e, h, c, f, 1.]))
}

/// The pairs that lie on one plane, or are seen by a camera that only turned.
pub(super) fn homography(pairs: &[Pair], scale: f64, slack: f64) -> Vec<Pair> {
    if pairs.len() < 4 {
        return Vec::new();
    }
    let fit = |points: &[Pair]| fit_homography(points, scale);
    let inliers = |h: DMat3| {
        pairs
            .iter()
            .copied()
            .filter(|&(a, b)| {
                let p = h * (a / scale).extend(1.);
                p.z > 0. && (p.truncate() * scale / p.z).distance(b) < 1.5 * slack
            })
            .collect::<Vec<_>>()
    };
    let mut best = Vec::new();
    let mut state = 73;
    for _ in 0..64 {
        let sample = sample::<4>(pairs.len(), &mut state).map(|i| pairs[i]);
        if let Some(h) = fit(&sample) {
            let mut keep = inliers(h);
            if keep.len() > best.len() {
                if let Some(h) = fit(&keep) {
                    keep = inliers(h);
                }
                if keep.len() > best.len() {
                    best = keep;
                }
                if best.len() * 10 >= pairs.len() * 9 {
                    break;
                }
            }
        }
    }
    best
}

/// The camera of the second frame if `inliers` lie on a plane: up to two fit.
/// The first camera is at the origin and the plane one unit away.
pub(super) fn from_plane(inliers: &[Pair], long: f64, zoom: f64) -> Vec<Pose> {
    let Some(h) = (inliers.len() >= 6)
        .then(|| fit_homography(inliers, long))
        .flatten()
    else {
        return Vec::new();
    };
    let k = DMat3::from_diagonal(DVec3::new(zoom / long, zoom / long, 1.));
    let mut h = k.inverse() * h * k;
    let Some((_, s, v)) = math::svd(h) else {
        return Vec::new();
    };
    h *= 1. / s.y;
    if h.determinant() < 0. {
        h *= -1.;
    }
    let (s1, s3) = ((s.x / s.y).powi(2), (s.z / s.y).powi(2));
    if s1 - s3 < 1e-8 {
        return Vec::new();
    }
    let (p, q) = (
        ((1. - s3).max(0.) / (s1 - s3)).sqrt(),
        ((s1 - 1.).max(0.) / (s1 - s3)).sqrt(),
    );
    // The two directions in the plane whose lengths stay.
    [q, -q]
        .into_iter()
        .filter_map(|q| {
            let u = v.x_axis * p + v.z_axis * q;
            let from = DMat3::from_cols(v.y_axis, u, v.y_axis.cross(u));
            let (a, b) = (h * v.y_axis, h * u);
            let turn = DMat3::from_cols(a, b, a.cross(b)) * from.transpose();
            let mut normal = v.y_axis.cross(u);
            let mut shift = (h - turn) * normal;
            if normal.z < 0. {
                (normal, shift) = (-normal, -shift);
            }
            // The plane is in front of both cameras.
            let seen = inliers
                .iter()
                .filter(|(a, b)| {
                    let depth = normal.dot(a.extend(zoom));
                    let there = turn * a.extend(zoom) + shift * depth;
                    depth > 0. && there.z > 0. && b.is_finite()
                })
                .count();
            (seen * 10 >= inliers.len() * 9).then(|| {
                let back = turn.transpose();
                Pose {
                    center: (-(back * shift)).to_array(),
                    rotation: DQuat::from_mat3(&back).normalize().to_array(),
                    zoom,
                }
            })
        })
        .collect()
}

/// The epipolar geometry most pairs agree on, in units of `long`.
pub(super) fn fundamental(pairs: &[Pair], long: f64, slack: f64) -> Option<DMat3> {
    if pairs.len() < 8 {
        return None;
    }
    type Rays = (DVec3, DVec3);
    let pairs: Vec<Rays> = pairs
        .iter()
        .map(|&(a, b)| ((a / long).extend(1.), (b / long).extend(1.)))
        .collect();
    let limit = (1.5 * slack / long).powi(2);
    let fit = |points: &[Rays]| {
        let m = math::null_vector(points.iter().map(|&(a, b)| {
            let (x, y, u, v) = (a.x, a.y, b.x, b.y);
            [u * x, u * y, u, v * x, v * y, v, x, y, 1.]
        }));
        let (u, s, v) = math::svd(DMat3::from_cols_array(&m).transpose())?;
        Some(u * DMat3::from_diagonal(DVec3::new(s.x, s.y, 0.)) * v.transpose())
    };
    let inliers = |m: DMat3| -> Vec<Rays> {
        pairs
            .iter()
            .copied()
            .filter(|&(a, b)| {
                let (l, r) = (m * a, m.transpose() * b);
                b.dot(l).powi(2)
                    < limit * (l.truncate().length_squared() + r.truncate().length_squared())
            })
            .collect()
    };
    let mut best = fit(&pairs).map_or_else(Vec::new, inliers);
    let mut state = 17u32;
    for _ in 0..128 {
        if best.len() == pairs.len() {
            break;
        }
        let indices = sample::<8>(pairs.len(), &mut state);
        if let Some(f) = fit(&indices.map(|i| pairs[i])) {
            let keep = inliers(f);
            if keep.len() > best.len() {
                best = keep;
            }
        }
    }
    for _ in 0..2 {
        if best.len() < 8 {
            return None;
        }
        let keep = inliers(fit(&best)?);
        if keep.len() < best.len() {
            break;
        }
        best = keep;
    }
    (best.len() >= 8).then(|| fit(&best)).flatten()
}

/// The camera of the second frame for a focal length, the first at the
/// origin and one unit away.
pub(super) fn from_epipolar(
    f: DMat3,
    pairs: &[Pair],
    long: f64,
    zoom: f64,
    slack: f64,
) -> Option<Pose> {
    let k = DMat3::from_diagonal(DVec3::new(zoom / long, zoom / long, 1.));
    let (u, _, v) = math::svd(k * f * k)?;
    let w = DMat3::from_cols(DVec3::Y, -DVec3::X, DVec3::Z);
    let origin = Pose::new(zoom);
    let mut best = None;
    let mut votes = 7;
    for twist in [w, w.transpose()] {
        let world = (u * twist * v.transpose()).transpose();
        for sign in [-1., 1.] {
            let pose = Pose {
                center: (world * u.z_axis * sign).to_array(),
                rotation: DQuat::from_mat3(&world).normalize().to_array(),
                zoom,
            };
            let n = pairs
                .iter()
                .filter(|&&(a, b)| {
                    triangulate([(origin, a), (pose, b)].into_iter()).is_some_and(|p| {
                        origin
                            .pixel(p)
                            .is_some_and(|xy| xy.distance(a) < 4. * slack)
                            && pose.pixel(p).is_some_and(|xy| xy.distance(b) < 4. * slack)
                    })
                })
                .count();
            if n > votes {
                votes = n;
                best = Some(pose);
            }
        }
    }
    best
}

/// Where the rays of `seen` meet best.
pub(super) fn triangulate(rays: impl Iterator<Item = (Pose, DVec2)>) -> Option<DVec3> {
    let mut lhs = DMat3::ZERO;
    let mut rhs = DVec3::ZERO;
    for (cam, xy) in rays {
        let ray = (cam.quat() * (xy / cam.zoom).extend(1.)).normalize();
        let normal = DMat3::IDENTITY - DMat3::from_cols(ray * ray.x, ray * ray.y, ray * ray.z);
        lhs += normal;
        rhs += normal * cam.position();
    }
    (lhs.determinant().abs() > 1e-10).then(|| lhs.inverse() * rhs)
}

/// The camera that saw the points `seen` at their pixels, found from `start`.
pub(super) fn resect(mut pose: Pose, seen: &[(DVec3, DVec2)], free: Free, slack: f64) -> Pose {
    let on = |i: usize| match i {
        0..3 => true,
        3..6 => free.position,
        _ => free.zoom != Zoom::Fixed,
    };
    let mut damping = 1e-4;
    for round in 0..18 {
        // Far off at first, every point pulls about the same; later the ones
        // that stay off let go.
        let far = round < 4;
        let scale = 2. * slack;
        let pull = |e: DVec2| {
            if far {
                scale / e.length().max(scale)
            } else {
                bundle::weight(e, scale)
            }
        };
        let cost = |pose: Pose| -> f64 {
            seen.iter()
                .map(|&(p, xy)| match pose.pixel(p) {
                    Some(v) if far => {
                        let e = v.distance(xy);
                        if e < scale {
                            e * e
                        } else {
                            scale * (2. * e - scale)
                        }
                    }
                    Some(v) => bundle::loss(v - xy, scale),
                    None => scale * scale * 1e4,
                })
                .sum()
        };
        let mut h = [[0.; 7]; 7];
        let mut g = [0.; 7];
        for &(p, xy) in seen {
            let Some(s) = bundle::slope(pose, p, xy) else {
                continue;
            };
            let w = pull(s.error);
            for i in (0..7).filter(|&i| on(i)) {
                g[i] += w * s.camera[i].dot(s.error);
                for j in (0..7).filter(|&j| on(j)) {
                    h[i][j] += w * s.camera[i].dot(s.camera[j]);
                }
            }
        }
        for (i, row) in h.iter_mut().enumerate() {
            row[i] += damping * row[i] + 1e-9;
            if row[i] <= 1e-9 {
                row[i] = 1.;
            }
        }
        let Some(step) = math::linear(h, g) else {
            break;
        };
        let trial = bundle::moved(pose, step);
        let (before, after) = (cost(pose), cost(trial));
        if after <= before {
            pose = trial;
            damping = (damping * 0.3).max(1e-8);
            if !far && before - after < 1e-6 * before {
                break;
            }
        } else {
            damping *= 10.;
        }
    }
    pose
}

/// Moves a point to where `seen` puts it, given the cameras.
pub(super) fn settle(
    mut point: DVec3,
    cameras: &[Option<Pose>],
    seen: &[(u32, DVec2)],
    scale: f64,
) -> DVec3 {
    let cost = |p: DVec3| -> f64 {
        seen.iter()
            .filter_map(|&(f, xy)| Some((cameras[f as usize]?, xy)))
            .map(|(c, xy)| {
                c.pixel(p)
                    .map_or(scale * scale * 20., |v| bundle::loss(v - xy, scale))
            })
            .sum()
    };
    let mut best = cost(point);
    for _ in 0..4 {
        let mut h = DMat3::ZERO;
        let mut g = DVec3::ZERO;
        for &(f, xy) in seen {
            let Some(s) = cameras[f as usize].and_then(|c| bundle::slope(c, point, xy)) else {
                continue;
            };
            let w = bundle::weight(s.error, scale);
            let [x, y] = s.point;
            h += DMat3::from_cols(x * x.x + y * y.x, x * x.y + y * y.y, x * x.z + y * y.z) * w;
            g += (x * s.error.x + y * s.error.y) * w;
        }
        let trace = h.x_axis.x + h.y_axis.y + h.z_axis.z;
        let h = h + DMat3::from_diagonal(DVec3::splat(1e-7 * trace + 1e-300));
        if h.determinant() <= 0. {
            break;
        }
        let trial = point + h.inverse() * g;
        let after = cost(trial);
        if after >= best {
            break;
        }
        let done = best - after < 1e-5 * best;
        (point, best) = (trial, after);
        if done {
            break;
        }
    }
    point
}
