use super::{Pose, Sample, math};
use bae_anim::glam::{DMat3, DQuat, DVec2, DVec3};
use std::collections::BTreeMap;

type Pair = (DVec3, DVec3);

pub(super) fn sample<const N: usize>(len: usize, state: &mut u32) -> [usize; N] {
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

fn fundamental(pairs: &[Pair], scale: f64) -> Option<DMat3> {
    if pairs.len() < 8 {
        return None;
    }
    let fit = |points: &[Pair]| {
        let m = math::null_vector(points.iter().map(|&(a, b)| {
            let (x, y, u, v) = (a.x, a.y, b.x, b.y);
            [u * x, u * y, u, v * x, v * y, v, x, y, 1.]
        }));
        let (u, s, v) = math::svd(DMat3::from_cols_array(&m).transpose())?;
        Some(u * DMat3::from_diagonal(DVec3::new(s.x, s.y, 0.)) * v.transpose())
    };
    let inliers = |m: DMat3| -> Vec<Pair> {
        pairs
            .iter()
            .copied()
            .filter(|&(a, b)| {
                let (l, r) = (m * a, m.transpose() * b);
                b.dot(l).powi(2) * scale * scale
                    < 2.25 * (l.truncate().length_squared() + r.truncate().length_squared())
            })
            .collect()
    };
    let mut best = fit(pairs).map_or_else(Vec::new, inliers);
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

/// Relative pose and focal length from the best supported essential decomposition.
pub(super) fn bootstrap(
    pairs: &[(DVec2, DVec2)],
    width: f64,
    focal: Option<f64>,
) -> Option<(Pose, f64)> {
    let rays: Vec<_> = pairs
        .iter()
        .map(|&(a, b)| ((a / width).extend(1.), (b / width).extend(1.)))
        .collect();
    let f = fundamental(&rays, width)?;
    let essential = |zoom: f64| {
        let k = DMat3::from_diagonal(DVec3::new(zoom / width, zoom / width, 1.));
        math::svd(k * f * k)
    };
    let zoom = focal.unwrap_or_else(|| {
        (0..65)
            .map(|i| width * (0.25_f64.ln() + i as f64 / 64. * 16_f64.ln()).exp())
            .min_by(|&a, &b| {
                let cost = |z| {
                    essential(z).map_or(f64::MAX, |(_, s, _)| {
                        (s.x - s.y) / s.x.max(1e-12) + 0.006 * (z / width).ln().abs()
                    })
                };
                cost(a).total_cmp(&cost(b))
            })
            .unwrap_or(width)
    });
    // Straight translation and small baselines leave the focal unconstrained.
    let zoom = if focal.is_none() && !(0.35..=3.).contains(&(zoom / width)) {
        width
    } else {
        zoom
    };
    let (u, _, v) = essential(zoom)?;
    let w = DMat3::from_cols(DVec3::Y, -DVec3::X, DVec3::Z);
    let origin = Pose::new(zoom);
    let mut best = None;
    let mut votes = 0;
    for twist in [w, w.transpose()] {
        let world = (u * twist * v.transpose()).transpose();
        for sign in [-1., 1.] {
            let pose = Pose {
                center: (world * u.z_axis * sign).to_array(),
                rotation: DQuat::from_mat3(&world).to_array(),
                zoom,
            };
            let n = pairs
                .iter()
                .filter(|&&(a, b)| {
                    triangulate([(origin, a), (pose, b)].into_iter()).is_some_and(|p| {
                        origin.pixel(p).is_some_and(|xy| xy.distance(a) < 4.)
                            && pose.pixel(p).is_some_and(|xy| xy.distance(b) < 4.)
                    })
                })
                .count();
            if n > votes {
                votes = n;
                best = Some((pose, zoom));
            }
        }
    }
    best.filter(|_| votes >= 8)
}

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

/// Robust damped Gauss-Newton pose update in local camera coordinates.
pub(super) fn refine(
    mut pose: Pose,
    samples: &[Sample],
    scene: &BTreeMap<u32, DVec3>,
    pan: bool,
    zoom: bool,
    incremental: bool,
) -> Option<Pose> {
    let mut damping = 1e-4;
    for iteration in 0..15 {
        let robust = !incremental || iteration >= 3;
        let rho = |r: f64| {
            if robust {
                2. * (1. + r * r / 4.).ln()
            } else {
                huber(r)
            }
        };
        let mut h = [[0.; 7]; 7];
        let mut g = [0.; 7];
        let mut cost = 0.;
        let mut count = 0;
        for obs in samples {
            let Some(&world) = scene.get(&obs.id) else {
                continue;
            };
            let p = pose.quat().conjugate() * (world - pose.position());
            if p.z < 1e-6 {
                continue;
            }
            let xy = p.truncate() / p.z;
            let pixel = xy * pose.zoom;
            let error = obs.xy() - pixel;
            let weight = if robust {
                1. / (1. + error.length_squared() / 4.)
            } else {
                2. / error.length().max(2.)
            };
            let deriv = |v: DVec3| (v.truncate() - xy * v.z) * (pose.zoom / p.z);
            let axes = [DVec3::X, DVec3::Y, DVec3::Z];
            let mut j = [DVec2::ZERO; 7];
            for i in 0..3 {
                j[i] = deriv(p.cross(axes[i]));
                if !pan {
                    j[i + 3] = deriv(-axes[i]);
                }
            }
            if zoom {
                j[6] = pixel;
            }
            for i in 0..7 {
                g[i] += weight * j[i].dot(error);
                for k in 0..7 {
                    h[i][k] += weight * j[i].dot(j[k]);
                }
            }
            cost += rho(error.length());
            count += 1;
        }
        if count < 6 {
            return None;
        }
        for (i, row) in h.iter_mut().enumerate() {
            row[i] += damping * (1. + row[i]);
        }
        let d = math::linear(h, g)?;
        let q = pose.quat();
        let trial = Pose {
            rotation: (q * DQuat::from_scaled_axis(DVec3::new(d[0], d[1], d[2])))
                .normalize()
                .to_array(),
            center: (pose.position() + q * DVec3::new(d[3], d[4], d[5])).to_array(),
            zoom: pose.zoom * d[6].clamp(-0.25, 0.25).exp(),
        };
        let next: f64 = samples
            .iter()
            .filter_map(|s| {
                let &p = scene.get(&s.id)?;
                pose.pixel(p)?;
                Some(trial.pixel(p).map_or(1e10, |xy| rho(xy.distance(s.xy()))))
            })
            .sum();
        if next <= cost {
            pose = trial;
            damping = (damping * 0.3).max(1e-8);
            if robust && (cost - next).abs() < 1e-6 {
                break;
            }
        } else {
            damping *= 10.;
        }
    }
    Some(pose)
}
fn huber(r: f64) -> f64 {
    if r < 2. { r * r * 0.5 } else { 2. * r - 2. }
}

/// Minimize pixel residuals rather than distances between rays. A missed
/// observation must not pull a good point away from all the other cameras.
pub(super) fn adjust_point(
    cameras: &[Pose],
    obs: &[(usize, DVec2)],
    old: Option<DVec3>,
) -> Option<DVec3> {
    if obs.len() < 2 {
        return None;
    }
    let cost = |p: DVec3| -> f64 {
        obs.iter()
            .map(|&(i, xy)| {
                cameras[i]
                    .pixel(p)
                    .map_or(f64::INFINITY, |x| (1. + x.distance_squared(xy) / 4.).ln())
            })
            .sum()
    };
    let candidate = triangulate(obs.iter().map(|&(i, xy)| (cameras[i], xy)));
    let (mut p, mut best) = old
        .into_iter()
        .chain(candidate)
        .map(|p| (p, cost(p)))
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    if !best.is_finite() {
        return None;
    }
    let mut h = DMat3::ZERO;
    let mut g = DVec3::ZERO;
    for &(i, xy) in obs {
        let c = cameras[i];
        let a = c.quat().conjugate() * (p - c.position());
        let uv = a.truncate() / a.z;
        let residual = xy - uv * c.zoom;
        let w = 1. / (1. + residual.length_squared() / 4.);
        for (axis, error) in [
            (DVec3::new(1., 0., -uv.x), residual.x),
            (DVec3::new(0., 1., -uv.y), residual.y),
        ] {
            let j = c.quat() * axis * (c.zoom / a.z);
            h += DMat3::from_cols(j * j.x, j * j.y, j * j.z) * w;
            g += j * (error * w);
        }
    }
    let damping = 1e-6 * (h.x_axis.x + h.y_axis.y + h.z_axis.z);
    let lhs = h + DMat3::IDENTITY * damping;
    if lhs.determinant() > 1e-14 {
        let trial = p + lhs.inverse() * g;
        let next = cost(trial);
        if next < best {
            p = trial;
            best = next;
        }
    }
    (old.is_some() || best < obs.len() as f64).then_some(p)
}
