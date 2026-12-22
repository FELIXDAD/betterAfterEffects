//! Bundle adjustment: all cameras, the focal length and all points at once.
//!
//! Points only meet through the cameras that see them, so each is solved in
//! terms of those and the cameras are left (the Schur complement). A camera
//! that is a little off drags its neighbours and points along; adjusted in
//! turns, cameras and points creep for hundreds of rounds instead.
use super::Pose;
use bae_anim::glam::{DMat3, DQuat, DVec2, DVec3};
use rayon::prelude::*;

/// One track: the cameras that saw the point and where.
#[derive(Clone, Debug, Default)]
pub(super) struct Track {
    pub seen: Vec<(u32, DVec2)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Zoom {
    Fixed,
    /// One value for all cameras.
    Shared,
    /// Each camera its own.
    Each,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Free {
    /// Cameras move; a tripod's only turn.
    pub position: bool,
    pub zoom: Zoom,
    /// The camera that stays as it is.
    pub anchor: usize,
}

/// Turn, move and zoom.
const DOF: usize = 7;

/// How much a residual counts against others: from about `scale` on less and
/// less (Cauchy).
pub(super) fn weight(error: DVec2, scale: f64) -> f64 {
    1. / (1. + error.length_squared() / (scale * scale))
}
pub(super) fn loss(error: DVec2, scale: f64) -> f64 {
    scale * scale * (1. + error.length_squared() / (scale * scale)).ln()
}

/// A camera ready to look at many points: its axes in the world, its place
/// and zoom.
#[derive(Clone, Copy)]
struct View {
    axes: DMat3,
    center: DVec3,
    zoom: f64,
}
impl From<Pose> for View {
    fn from(pose: Pose) -> Self {
        Self {
            axes: DMat3::from_quat(pose.quat()),
            center: pose.position(),
            zoom: pose.zoom,
        }
    }
}

/// What one measurement says: how far it is off, and how its pixel moves
/// with the camera (columns of [`DOF`]) and along the world's axes.
pub(super) struct Slope {
    pub error: DVec2,
    pub camera: [DVec2; DOF],
    /// The point's effect on x and on y.
    pub point: [DVec3; 2],
}
impl View {
    fn slope(&self, point: DVec3, xy: DVec2) -> Option<Slope> {
        let p = self.axes.transpose() * (point - self.center);
        if p.z < 1e-6 {
            return None;
        }
        let f = self.zoom;
        let near = f / p.z;
        let (u, v) = (p.x / p.z, p.y / p.z);
        let pixel = DVec2::new(u, v) * f;
        let [x, y, z] = [self.axes.x_axis, self.axes.y_axis, self.axes.z_axis];
        Some(Slope {
            error: xy - pixel,
            camera: [
                DVec2::new(f * u * v, f * (1. + v * v)),
                DVec2::new(-f * (1. + u * u), -f * u * v),
                DVec2::new(f * v, -f * u),
                DVec2::new(-near, 0.),
                DVec2::new(0., -near),
                DVec2::new(near * u, near * v),
                pixel,
            ],
            point: [(x - z * u) * near, (y - z * v) * near],
        })
    }
}
/// [`Slope`] of a point seen at `xy`; nothing behind the camera.
pub(super) fn slope(camera: Pose, point: DVec3, xy: DVec2) -> Option<Slope> {
    View::from(camera).slope(point, xy)
}

pub(super) fn moved(camera: Pose, step: [f64; DOF]) -> Pose {
    let q = camera.quat();
    let [a, b, c, x, y, z, zoom] = step;
    Pose {
        rotation: (q * DQuat::from_scaled_axis(DVec3::new(a, b, c)))
            .normalize()
            .to_array(),
        center: (camera.position() + q * DVec3::new(x, y, z)).to_array(),
        zoom: camera.zoom * zoom.clamp(-0.3, 0.3).exp(),
    }
}

fn total(cameras: &[Pose], points: &[DVec3], tracks: &[Track], scale: f64, most: usize) -> f64 {
    let views: Vec<View> = cameras.iter().map(|&c| c.into()).collect();
    let part = |(tracks, points): (&[Track], &[DVec3])| {
        let mut sum = 0.;
        for (track, &point) in tracks.iter().zip(points) {
            // The logarithm of the product, not one per measurement.
            let mut product = 1.;
            for &(c, xy) in &track.seen {
                let view = &views[c as usize];
                let p = view.axes.transpose() * (point - view.center);
                if p.z < 1e-6 {
                    sum += 20.;
                    continue;
                }
                let e = (p.truncate() * (view.zoom / p.z) - xy).length_squared();
                product *= 1. + e / (scale * scale);
                if product > 1e200 {
                    sum += product.ln();
                    product = 1.;
                }
            }
            sum += product.ln();
        }
        sum
    };
    // Added up in order: the same measurements give the same cameras.
    let parts: Vec<f64> = tracks
        .par_chunks(most)
        .zip(points.par_chunks(most))
        .map(part)
        .collect();
    parts.iter().sum::<f64>() * scale * scale
}

/// A symmetric matrix by its lower triangle, row by row.
struct Symmetric {
    n: usize,
    cells: Vec<f64>,
}
impl Symmetric {
    fn new(n: usize) -> Self {
        Self {
            n,
            cells: vec![0.; n * (n + 1) / 2],
        }
    }
    fn row(&mut self, row: usize) -> &mut [f64] {
        let start = row * (row + 1) / 2;
        &mut self.cells[start..start + row + 1]
    }
    /// Solves for `rhs` in place (Cholesky); `false` if not positive.
    fn solve(&mut self, rhs: &mut [f64]) -> bool {
        fn dot(a: &[f64], b: &[f64]) -> f64 {
            let mut lanes = [0.; 8];
            let (a8, a1) = a.as_chunks::<8>();
            let (b8, b1) = b.as_chunks::<8>();
            for (x, y) in a8.iter().zip(b8) {
                for i in 0..8 {
                    lanes[i] += x[i] * y[i];
                }
            }
            lanes.iter().sum::<f64>() + a1.iter().zip(b1).map(|(x, y)| x * y).sum::<f64>()
        }
        // Frames far apart share no tracks: rows start with zeros, and stay so.
        let mut starts = Vec::with_capacity(self.n);
        for r in 0..self.n {
            let (done, rest) = self.cells.split_at_mut(r * (r + 1) / 2);
            let row = &mut rest[..=r];
            let start = row.iter().position(|v| *v != 0.).unwrap_or(r);
            for c in start..r {
                let other = &done[c * (c + 1) / 2..][..=c];
                let from = start.max(starts[c]).min(c);
                row[c] = (row[c] - dot(&row[from..c], &other[from..c])) / other[c];
            }
            let d = row[r] - dot(&row[start..r], &row[start..r]);
            if d.is_nan() || d <= 1e-300 {
                return false;
            }
            row[r] = d.sqrt();
            starts.push(start);
        }
        for r in 0..self.n {
            let start = starts[r];
            let row = &*self.row(r);
            rhs[r] = (rhs[r] - dot(&row[start..r], &rhs[start..r])) / row[r];
        }
        for r in (0..self.n).rev() {
            let start = starts[r];
            let row = &*self.row(r);
            let x = rhs[r] / row[r];
            rhs[r] = x;
            for (v, a) in rhs[start..r].iter_mut().zip(&row[start..r]) {
                *v -= a * x;
            }
        }
        true
    }
}

/// Adjusts cameras and points to the measurements, at most `rounds` times.
/// Every track's cameras come in order.
pub(super) fn adjust(
    cameras: &mut [Pose],
    points: &mut [DVec3],
    tracks: &[Track],
    free: Free,
    scale: f64,
    (rounds, enough): (usize, f64),
    cancelled: &(dyn Fn() -> bool + Sync),
) {
    match (free.position, free.zoom == Zoom::Each) {
        (true, false) => run(
            cameras,
            points,
            tracks,
            free,
            [0, 1, 2, 3, 4, 5],
            scale,
            (rounds, enough),
            cancelled,
        ),
        (true, true) => run(
            cameras,
            points,
            tracks,
            free,
            [0, 1, 2, 3, 4, 5, 6],
            scale,
            (rounds, enough),
            cancelled,
        ),
        (false, false) => run(
            cameras,
            points,
            tracks,
            free,
            [0, 1, 2],
            scale,
            (rounds, enough),
            cancelled,
        ),
        (false, true) => run(
            cameras,
            points,
            tracks,
            free,
            [0, 1, 2, 6],
            scale,
            (rounds, enough),
            cancelled,
        ),
    }
}

/// The cameras' equations, the points solved in terms of them.
struct System<'a, const D: usize> {
    views: &'a [View],
    dof: [usize; D],
    shared: bool,
    scale: f64,
    damping: f64,
}
impl<const D: usize> System<'_, D> {
    /// What `tracks` add to them, and each point's part to `solved`. More
    /// than `most` tracks are shared out, always in the same way: the same
    /// measurements give the same cameras.
    fn sum(
        &self,
        tracks: &[Track],
        points: &[DVec3],
        solved: &mut [(DMat3, DVec3)],
        most: usize,
    ) -> (Symmetric, Vec<f64>) {
        if tracks.len() > most {
            let half = tracks.len() / 2;
            let (tracks, more_tracks) = tracks.split_at(half);
            let (points, more_points) = points.split_at(half);
            let (solved, more_solved) = solved.split_at_mut(half);
            let ((mut lhs, mut rhs), more) = rayon::join(
                || self.sum(tracks, points, solved, most),
                || self.sum(more_tracks, more_points, more_solved, most),
            );
            let add = |a: &mut [f64], b: &[f64]| a.iter_mut().zip(b).for_each(|(a, b)| *a += b);
            add(&mut lhs.cells, &more.0.cells);
            add(&mut rhs, &more.1);
            return (lhs, rhs);
        }
        let &Self {
            views,
            dof,
            shared,
            scale,
            damping,
        } = self;
        let last = views.len() * D;
        let n = last + usize::from(shared);
        let mut lhs = Symmetric::new(n);
        let mut rhs = vec![0.; n];
        // A track's cameras, and how each of their unknowns pulls the point,
        // in coordinates where the point's own part is one.
        let mut seen: Vec<usize> = Vec::new();
        let mut pulls: Vec<[[f64; D]; 3]> = Vec::new();
        for ((track, &point), solved) in tracks.iter().zip(points).zip(solved) {
            seen.clear();
            pulls.clear();
            let mut own = DMat3::ZERO;
            let mut side = DVec3::ZERO;
            let mut zoomed = DVec3::ZERO;
            for &(c, xy) in &track.seen {
                let Some(s) = views[c as usize].slope(point, xy) else {
                    continue;
                };
                let w = weight(s.error, scale);
                let [px, py] = s.point;
                let (wx, wy) = (px * w, py * w);
                own += DMat3::from_cols(
                    wx * px.x + wy * py.x,
                    wx * px.y + wy * py.y,
                    wx * px.z + wy * py.z,
                );
                side += wx * s.error.x + wy * s.error.y;
                let base = c as usize * D;
                let slopes = dof.map(|d| s.camera[d]);
                for i in 0..D {
                    let j = slopes[i] * w;
                    rhs[base + i] += j.dot(s.error);
                    let row = &mut lhs.row(base + i)[base..];
                    for k in 0..=i {
                        row[k] += j.dot(slopes[k]);
                    }
                }
                if shared {
                    let z = s.camera[6];
                    rhs[last] += w * z.dot(s.error);
                    let row = lhs.row(last);
                    for k in 0..D {
                        row[base + k] += w * z.dot(slopes[k]);
                    }
                    row[last] += w * z.length_squared();
                    zoomed += wx * z.x + wy * z.y;
                }
                seen.push(base);
                let mut pull = [[0.; D]; 3];
                for k in 0..D {
                    let v = wx * slopes[k].x + wy * slopes[k].y;
                    (pull[0][k], pull[1][k], pull[2][k]) = (v.x, v.y, v.z);
                }
                pulls.push(pull);
            }
            // The point's part as a product of a triangle with itself.
            let own = own
                + DMat3::from_diagonal(
                    DVec3::new(own.x_axis.x, own.y_axis.y, own.z_axis.z) * damping
                        + DVec3::splat(1e-9 * (own.x_axis.x + own.y_axis.y + own.z_axis.z) + 1e-30),
                );
            let a = own.x_axis.x.sqrt();
            let (b, d) = (own.x_axis.y / a, own.x_axis.z / a);
            let c = (own.y_axis.y - b * b).max(1e-300).sqrt();
            let e = (own.y_axis.z - b * d) / c;
            let f = (own.z_axis.z - d * d - e * e).max(1e-300).sqrt();
            let whiten = |v: DVec3| {
                let x = v.x / a;
                let y = (v.y - b * x) / c;
                DVec3::new(x, y, (v.z - d * x - e * y) / f)
            };
            *solved = (own.inverse(), side);
            let side = whiten(side);
            let zoomed = whiten(zoomed);
            for pull in &mut pulls {
                let [x, y, z] = pull;
                for k in 0..D {
                    x[k] /= a;
                    y[k] = (y[k] - b * x[k]) / c;
                    z[k] = (z[k] - d * x[k] - e * y[k]) / f;
                }
            }
            for (at, (&base, [x, y, z])) in seen.iter().zip(&pulls).enumerate() {
                for i in 0..D {
                    let v = DVec3::new(x[i], y[i], z[i]);
                    rhs[base + i] -= v.dot(side);
                    let row = lhs.row(base + i);
                    for (&other, [x, y, z]) in seen[..at].iter().zip(&pulls) {
                        let cells: &mut [f64; D] =
                            (&mut row[other..other + D]).try_into().expect("a camera");
                        for k in 0..D {
                            cells[k] -= v.x * x[k] + v.y * y[k] + v.z * z[k];
                        }
                    }
                    for k in 0..=i {
                        row[base + k] -= v.x * x[k] + v.y * y[k] + v.z * z[k];
                    }
                }
                if shared {
                    let row = &mut lhs.row(last)[base..base + D];
                    for k in 0..D {
                        row[k] -= zoomed.x * x[k] + zoomed.y * y[k] + zoomed.z * z[k];
                    }
                }
            }
            if shared {
                rhs[last] -= zoomed.dot(side);
                lhs.row(last)[last] -= zoomed.length_squared();
            }
        }
        (lhs, rhs)
    }
}

/// Each camera has `D` unknowns in a row, `dof` of [`DOF`]; a shared zoom is
/// the last of all.
#[allow(clippy::too_many_arguments)]
fn run<const D: usize>(
    cameras: &mut [Pose],
    points: &mut [DVec3],
    tracks: &[Track],
    free: Free,
    dof: [usize; D],
    scale: f64,
    (rounds, enough): (usize, f64),
    cancelled: &(dyn Fn() -> bool + Sync),
) {
    let shared = free.zoom == Zoom::Shared;
    let last = cameras.len() * D;
    let n = last + usize::from(shared);
    // Tracks to a thread. A few cameras are solved on one: others try other
    // starts.
    let most = if cameras.len() < 10 {
        tracks.len().max(1)
    } else {
        (tracks.len() / 12).max(50)
    };
    let mut cost = total(cameras, points, tracks, scale, most);
    let mut damping = 1e-4;
    let mut stuck = 0;
    let mut inverses = vec![(DMat3::ZERO, DVec3::ZERO); tracks.len()];
    for _ in 0..rounds {
        if cancelled() {
            return;
        }
        let views: Vec<View> = cameras.iter().map(|&c| c.into()).collect();
        let system = System {
            views: &views,
            dof,
            shared,
            scale,
            damping,
        };
        let (mut lhs, mut rhs) = system.sum(tracks, points, &mut inverses, most);

        for i in 0..n {
            let d = &mut lhs.row(i)[i];
            *d += damping * *d + 1e-9;
            if i / D == free.anchor && i % D < 6 && dof[i % D] < 6 {
                *d += 1e30;
            } else if i == last {
                // The zoom of a shot that never turns is anyone's guess: it
                // stays unless the measurements say otherwise.
                *d += 1e-2 * scale * scale;
            }
        }
        let mut better = false;
        if lhs.solve(&mut rhs) {
            let steps: Vec<[f64; DOF]> = (0..cameras.len())
                .map(|c| {
                    let mut step = [0.; DOF];
                    for (i, &d) in dof.iter().enumerate() {
                        step[d] = rhs[c * D + i];
                    }
                    if shared {
                        step[6] = rhs[last];
                    }
                    step
                })
                .collect();
            let trial: Vec<Pose> = cameras
                .iter()
                .zip(&steps)
                .map(|(&c, &s)| moved(c, s))
                .collect();
            let trial_points: Vec<DVec3> = tracks
                .par_iter()
                .with_min_len(most)
                .zip(&*points)
                .zip(&inverses)
                .map(|((track, &point), &(inverse, side))| {
                    let mut side = side;
                    for &(c, xy) in &track.seen {
                        let Some(s) = views[c as usize].slope(point, xy) else {
                            continue;
                        };
                        let step = &steps[c as usize];
                        let mut shift = DVec2::ZERO;
                        for (camera, step) in s.camera.iter().zip(step) {
                            shift += *camera * *step;
                        }
                        let [px, py] = s.point;
                        side -= (px * shift.x + py * shift.y) * weight(s.error, scale);
                    }
                    point + inverse * side
                })
                .collect();
            let after = total(&trial, &trial_points, tracks, scale, most);
            if after < cost {
                let gain = (cost - after) / cost;
                cameras.copy_from_slice(&trial);
                points.copy_from_slice(&trial_points);
                cost = after;
                if gain < enough {
                    return;
                }
                better = true;
            }
        }
        if better {
            damping = (damping * 0.2).max(1e-9);
            stuck = 0;
        } else {
            damping = (damping * 8.).max(1e-6);
            stuck += 1;
            if stuck > 6 {
                return;
            }
        }
    }
}
