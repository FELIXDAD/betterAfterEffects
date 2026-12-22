//! Choose a supported baseline and distinguish depth from a single image homography.
use super::{Measurements, Pose, Settings, geometry, math};
use bae_anim::glam::{DMat3, DVec2, DVec3};
use std::collections::BTreeMap;

type Pair = (DVec2, DVec2);
type Matches = Vec<(u32, Pair)>;

pub(super) struct Seed {
    pub start: usize,
    pub zoom: f64,
    pub pan: bool,
    pub plane: Option<DVec3>,
    pub scene: BTreeMap<u32, DVec3>,
}

fn fit_homography(points: &[Pair], scale: f64) -> Option<DMat3> {
    // Centered composition coordinates in units of the supplied scale.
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

fn homography(pairs: &[Pair], scale: f64) -> Vec<Pair> {
    let fit = |points: &[Pair]| fit_homography(points, scale);
    let inliers = |h: DMat3| {
        pairs
            .iter()
            .copied()
            .filter(|&(a, b)| {
                let p = h * (a / scale).extend(1.);
                p.z > 0. && (p.truncate() * scale / p.z).distance(b) < 1.75
            })
            .collect::<Vec<_>>()
    };
    let mut best = Vec::new();
    let mut state = 73;
    for _ in 0..64 {
        let sample = geometry::sample::<4>(pairs.len(), &mut state).map(|i| pairs[i]);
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

// The normalized homography preserves lengths on the tangent plane after
// division by the middle singular value. Of the two possible normals, prefer
// the one facing the optical axis (the other can pass through the image).
fn plane_normal(inliers: &[Pair], zoom: f64) -> Option<DVec3> {
    let h = fit_homography(inliers, zoom)?;
    let (_, s, v) = math::svd(h)?;
    let x = v.x_axis * (s.x * s.x - s.y * s.y).max(0.).sqrt();
    let z = v.z_axis * (s.y * s.y - s.z * s.z).max(0.).sqrt();
    let mut n = if (x + z).z.abs() > (x - z).z.abs() {
        x + z
    } else {
        x - z
    };
    n = n.try_normalize()?;
    if n.z < 0. {
        n = -n;
    }
    (n.z > 0.25
        && inliers
            .iter()
            .all(|(a, _)| a.extend(zoom).dot(n) > zoom * 0.05))
    .then_some(n)
}

// A tripod maps bearings by rotation alone. Fit that rotation for each plausible
// focal length. Pure roll and static shots cannot determine focal length.
fn rotation(pairs: &[Pair], scale: f64, specified: Option<f64>, variable: bool) -> (f64, f64) {
    let homography = variable.then(|| fit_homography(pairs, scale)).flatten();
    let cost = |f: f64| {
        // H K1 is proportional to K2 R. Row lengths cancel the rotation even
        // when a zoom is accompanied by a pan.
        let ratio = homography.map_or(1., |h| {
            let k = DMat3::from_diagonal(DVec3::new(f / scale, f / scale, 1.));
            let rows = (h * k).transpose();
            ((rows.x_axis.length() + rows.y_axis.length()) * scale
                / (2. * rows.z_axis.length() * f))
                .clamp(0.2, 5.)
        });
        let mut m = DMat3::ZERO;
        for &(a, b) in pairs {
            let x = a.extend(f).normalize();
            let y = b.extend(f * ratio).normalize();
            m += DMat3::from_cols(y * x.x, y * x.y, y * x.z);
        }
        let Some((u, _, v)) = math::svd(m) else {
            return f64::INFINITY;
        };
        let r = u * v.transpose();
        let error = pairs
            .iter()
            .map(|&(a, b)| {
                let p = r * a.extend(f);
                (p.truncate() * (f * ratio / p.z)).distance(b).min(5.)
            })
            .sum::<f64>()
            / pairs.len() as f64;
        error + 0.07 * (f / scale).ln().abs()
    };
    if let Some(f) = specified {
        return (f, cost(f));
    }
    let mut best = (scale, cost(scale));
    for k in -24..=24 {
        let f = scale * (k as f64 * 0.05).exp();
        let e = cost(f);
        if e < best.1 {
            best = (f, e);
        }
    }
    let coarse = best.0;
    for k in -5..=5 {
        let f = coarse * (k as f64 * 0.005).exp();
        let e = cost(f);
        if e < best.1 {
            best = (f, e);
        }
    }
    best
}

// Nearly collinear or tightly clustered tracks leave pose axes unconstrained.
fn spread(pairs: &Matches, scale: f64) -> bool {
    let mean = pairs.iter().map(|(_, (a, _))| *a).sum::<DVec2>() / pairs.len() as f64;
    let mut sum = DVec3::ZERO;
    for (_, (a, _)) in pairs {
        let d = *a - mean;
        sum += DVec3::new(d.x * d.x, d.y * d.y, d.x * d.y);
    }
    let variance = (sum.x + sum.y - (sum.x - sum.y).hypot(2. * sum.z)) * 0.5 / pairs.len() as f64;
    variance > (scale * 0.008).powi(2)
}

fn depth(pairs: &Matches, scale: f64, focal: Option<f64>) -> Option<(f64, BTreeMap<u32, DVec3>)> {
    let endpoints: Vec<_> = pairs.iter().map(|&(_, p)| p).collect();
    let (pose, f) = geometry::bootstrap(&endpoints, scale, focal)?;
    let origin = Pose::new(f);
    let mut scene = BTreeMap::new();
    for &(id, (a, b)) in pairs {
        if let Some(p) = geometry::triangulate([(origin, a), (pose, b)].into_iter())
            && pose.pixel(p).is_some_and(|v| v.distance(b) < 3.)
            && origin.pixel(p).is_some_and(|v| v.distance(a) < 3.)
        {
            scene.insert(id, p);
        }
    }
    Some((f, scene))
}

pub(super) fn choose(
    frames: &[Measurements],
    scale: f64,
    settings: Settings,
    specified: Option<f64>,
    check: impl Fn() -> Result<(), String>,
) -> Result<Seed, String> {
    let mut candidates = Vec::new();
    let n = frames.len();
    // The eight-point minimum applies only to a depth reconstruction.
    let minimum = if settings.method == 3 { 8 } else { 6 };
    // Bound the number of trials even on long clips. Score overlap as well as
    // displacement so a distant pair held together by a few bad tracks loses.
    for start in (0..n - 1).step_by((n / 10).max(1)) {
        check()?;
        let first: BTreeMap<_, _> = frames[start]
            .samples
            .iter()
            .map(|s| (s.id, s.xy()))
            .collect();
        let mut last = 0;
        for gap in [1, 3, 6, 12, 24, 48, 96] {
            let end = (start + gap).min(n - 1);
            if end == last {
                break;
            }
            last = end;
            let pairs: Matches = frames[end]
                .samples
                .iter()
                .filter_map(|s| Some((s.id, (*first.get(&s.id)?, s.xy()))))
                .collect();
            if pairs.len() < minimum || !spread(&pairs, scale) {
                continue;
            }
            let mut lengths: Vec<_> = pairs.iter().map(|(_, (a, b))| a.distance(*b)).collect();
            lengths.sort_by(f64::total_cmp);
            let score =
                pairs.len() as f64 * (1. + lengths[lengths.len() / 2].min(scale * 0.12)).sqrt();
            candidates.push((score, start, pairs));
        }
    }
    if candidates.is_empty() {
        return Err(super::FEATURES.into());
    }
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut best = None;
    let mut high = 0.;
    let mut focals = Vec::new();
    let mut selected = Vec::new();
    for (score, start, pairs) in candidates.into_iter().take(10) {
        check()?;
        let endpoints: Vec<_> = pairs.iter().map(|&(_, p)| p).collect();
        let plane = homography(&endpoints, scale);
        let planar = plane.len() >= 6 && plane.len() * 4 >= pairs.len() * 3;
        let mut zoom = specified.unwrap_or(scale);
        let mut pan = settings.method == 5;
        let mut flat = settings.method == 4;
        if pan || (settings.method == 1 && planar) {
            let (f, e) = rotation(
                if plane.len() >= 6 { &plane } else { &endpoints },
                scale,
                specified,
                settings.shot == 2,
            );
            pan |= e < 0.65 && (specified.is_some() || f < 3.2 * scale);
            flat = !pan;
            if pan {
                zoom = f;
            }
        }
        let normal = flat.then(|| plane_normal(&plane, zoom).unwrap_or(DVec3::Z));
        let mut scene = BTreeMap::new();
        if pan || flat {
            for s in &frames[start].samples {
                let ray = s.xy().extend(zoom);
                let depth = zoom / ray.dot(normal.unwrap_or(DVec3::Z));
                if depth > 0. && depth.is_finite() {
                    scene.insert(s.id, ray * depth);
                }
            }
        } else if let Some((f, points)) = depth(&pairs, scale, specified) {
            zoom = f;
            scene = points;
        }
        let support = scene.len().min(pairs.len());
        let quality = score * support as f64 / pairs.len() as f64;
        if !pan && !flat && support * 2 >= pairs.len() {
            focals.push(zoom);
        }
        if support >= (if pan || flat { 6 } else { 8 }) && quality > high {
            selected = pairs;
            high = quality;
            best = Some(Seed {
                start,
                zoom,
                pan,
                plane: normal,
                scene,
            });
        }
        if high > 0.88 * score
            && (n < 6
                || specified.is_some()
                || settings.shot == 2
                || focals.len() >= 5
                || pan
                || flat)
        {
            break;
        }
    }
    let mut best = best.ok_or_else(|| super::DEPTH.to_string())?;
    // Aggregate calibration from well-supported pairs. A single baseline
    // with little rotation can bias every subsequent depth estimate.
    if !best.pan
        && best.plane.is_none()
        && specified.is_none()
        && settings.shot != 2
        && focals.len() >= 3
    {
        focals.sort_by(f64::total_cmp);
        let median = focals[focals.len() / 2];
        if median != best.zoom
            && let Some((f, scene)) = depth(&selected, scale, Some(median))
            && scene.len() >= 8
            && scene.len() * 10 >= best.scene.len() * 9
        {
            best.zoom = f;
            best.scene = scene;
        }
    }
    Ok(best)
}

// Split suspect links before picking keyframes. The outer part of the frame
// usually contains static background even if a foreground object dominates
// the middle. Use the observed scatter so parallax and shake are allowed.
pub(super) fn split_tracks(
    frames: &mut [Measurements],
    size: [u32; 2],
    check: impl Fn() -> Result<(), String>,
) -> Result<(), String> {
    fn median(mut values: Vec<f64>) -> f64 {
        let mid = values.len() / 2;
        *values.select_nth_unstable_by(mid, f64::total_cmp).1
    }
    let extent = DVec2::new(size[0] as f64, size[1] as f64);
    let mut next = frames
        .iter()
        .flat_map(|f| f.samples.iter())
        .map(|s| s.id)
        .max()
        .unwrap_or_default();
    let mut previous = BTreeMap::<u32, (DVec2, u32)>::new();
    for f in frames {
        check()?;
        let mut flow = Vec::new();
        let mut edge = Vec::new();
        for s in &f.samples {
            if let Some(&(xy, _)) = previous.get(&s.id) {
                let v = s.xy() - xy;
                flow.push(v);
                if (xy / extent).abs().max_element() > 0.36 {
                    edge.push(v);
                }
            }
        }
        let mut motion = DVec2::ZERO;
        let mut limit = f64::INFINITY;
        for data in [&edge, &flow] {
            if data.len() < 12 {
                continue;
            }
            motion = DVec2::new(
                median(data.iter().map(|v| v.x).collect()),
                median(data.iter().map(|v| v.y).collect()),
            );
            let mad = median(data.iter().map(|v| v.distance(motion)).collect());
            limit = (3.5 * mad).max(3.);
            if mad < 6. {
                break;
            }
        }
        let mut current = BTreeMap::new();
        let mut linked = 0;
        for s in &mut f.samples {
            let raw = s.id;
            if let Some(&(xy, id)) = previous.get(&raw) {
                if (s.xy() - xy).distance(motion) > limit {
                    next = next.checked_add(1).ok_or(super::LINKS)?;
                    s.id = next;
                } else {
                    linked += 1;
                    s.id = id;
                }
            }
            current.insert(raw, (s.xy(), s.id));
        }
        if !previous.is_empty() && linked < 6 {
            return Err(super::LINKS.into());
        }
        previous = current;
    }
    Ok(())
}
