//! Track Mask (AE: Animation ▸ Track Mask, the Tracker panel's Method and
//! Track Selected Masks): the image inside each selected mask is followed
//! from frame to frame and the mask path moves with it, by the transform the
//! chosen method allows.

use super::*;
use bae_anim::glam::{DAffine2, DMat2, DMat3, DVec3};
use bae_model::BezierPath;

/// AE's two face-tracking Methods, after the others in its popup; BAE lists
/// them greyed (they need a face landmark model).
pub(crate) const FACE_METHODS: [&str; 2] = [
    "Face Tracking (Outline Only)",
    "Face Tracking (Detailed Features)",
];

/// The Tracker panel's Method for masks (AE's order; AE's two face-tracking
/// methods are not offered).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MaskMethod {
    Position,
    PositionRotation,
    #[default]
    PositionScaleRotation,
    PositionScaleRotationSkew,
    Perspective,
}

impl MaskMethod {
    pub(crate) const ALL: [(MaskMethod, &'static str); 5] = [
        (MaskMethod::Position, "Position"),
        (MaskMethod::PositionRotation, "Position & Rotation"),
        (
            MaskMethod::PositionScaleRotation,
            "Position, Scale & Rotation",
        ),
        (
            MaskMethod::PositionScaleRotationSkew,
            "Position, Scale, Rotation & Skew",
        ),
        (MaskMethod::Perspective, "Perspective"),
    ];

    /// The method with the fewest degrees of freedom that `points`
    /// correspondences can still determine.
    fn within(self, points: usize) -> Option<MaskMethod> {
        use MaskMethod::*;
        let need = |m: MaskMethod| match m {
            Position => 1,
            PositionRotation | PositionScaleRotation => 2,
            PositionScaleRotationSkew => 3,
            Perspective => 4,
        };
        [
            self,
            PositionScaleRotationSkew,
            PositionScaleRotation,
            Position,
        ]
        .into_iter()
        .find(|m| need(*m) <= points && need(*m) <= need(self))
    }
}

/// How a mask moves from one frame to the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Warp {
    Affine(DAffine2),
    Homography(DMat3),
}

impl Warp {
    pub(crate) fn point(&self, p: DVec2) -> DVec2 {
        match self {
            Warp::Affine(a) => a.transform_point2(p),
            Warp::Homography(h) => {
                let v = *h * DVec3::new(p.x, p.y, 1.0);
                DVec2::new(v.x, v.y) / v.z
            }
        }
    }

    /// `path` moved: its vertices, and its tangent handles as points.
    pub(crate) fn path(&self, path: &BezierPath) -> BezierPath {
        let mut out = path.clone();
        for (i, v) in path.vertices.iter().enumerate() {
            let v = DVec2::from(*v);
            let nv = self.point(v);
            out.vertices[i] = nv.to_array();
            if let Some(t) = path.in_tangents.get(i) {
                out.in_tangents[i] = (self.point(v + DVec2::from(*t)) - nv).to_array();
            }
            if let Some(t) = path.out_tangents.get(i) {
                out.out_tangents[i] = (self.point(v + DVec2::from(*t)) - nv).to_array();
            }
        }
        out
    }
}

/// The transform of `method` that best takes `from` to `to` (least squares;
/// Perspective needs four points). `None` without enough points.
pub(crate) fn fit(method: MaskMethod, from: &[DVec2], to: &[DVec2]) -> Option<Warp> {
    let n = from.len().min(to.len());
    let method = method.within(n)?;
    let mean = |v: &[DVec2]| v[..n].iter().copied().sum::<DVec2>() / n as f64;
    let (pc, qc) = (mean(from), mean(to));
    let linear = match method {
        MaskMethod::Position => DMat2::IDENTITY,
        MaskMethod::PositionRotation | MaskMethod::PositionScaleRotation => {
            // Procrustes: the rotation (and uniform scale) between the
            // centered point sets.
            let (mut dot, mut cross, mut norm) = (0.0, 0.0, 0.0);
            for (p, q) in from[..n].iter().zip(&to[..n]) {
                let (p, q) = (*p - pc, *q - qc);
                dot += p.dot(q);
                cross += p.perp_dot(q);
                norm += p.length_squared();
            }
            if norm < 1e-9 {
                DMat2::IDENTITY
            } else {
                let angle = cross.atan2(dot);
                let scale = if method == MaskMethod::PositionScaleRotation {
                    dot.hypot(cross) / norm
                } else {
                    1.0
                };
                DMat2::from_angle(angle) * scale
            }
        }
        MaskMethod::PositionScaleRotationSkew => {
            // A = (Σ q pᵀ)(Σ p pᵀ)⁻¹ on centered points.
            let (mut qp, mut pp) = (DMat2::ZERO, DMat2::ZERO);
            for (p, q) in from[..n].iter().zip(&to[..n]) {
                let (p, q) = (*p - pc, *q - qc);
                qp += DMat2::from_cols(q * p.x, q * p.y);
                pp += DMat2::from_cols(p * p.x, p * p.y);
            }
            if pp.determinant().abs() < 1e-9 {
                return fit(MaskMethod::PositionScaleRotation, from, to);
            }
            qp * pp.inverse()
        }
        MaskMethod::Perspective => return homography(&from[..4], &to[..4]),
    };
    Some(Warp::Affine(DAffine2::from_mat2_translation(
        linear,
        qc - linear * pc,
    )))
}

/// The homography taking the four points `from` to `to`.
fn homography(from: &[DVec2], to: &[DVec2]) -> Option<Warp> {
    // h33 = 1; two equations per point, solved by Gaussian elimination.
    let mut a = [[0.0f64; 9]; 8];
    for i in 0..4 {
        let (p, q) = (from[i], to[i]);
        a[2 * i] = [p.x, p.y, 1.0, 0.0, 0.0, 0.0, -q.x * p.x, -q.x * p.y, q.x];
        a[2 * i + 1] = [0.0, 0.0, 0.0, p.x, p.y, 1.0, -q.y * p.x, -q.y * p.y, q.y];
    }
    for col in 0..8 {
        let pivot = (col..8).max_by(|x, y| a[*x][col].abs().total_cmp(&a[*y][col].abs()))?;
        if a[pivot][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, pivot);
        for row in 0..8 {
            if row != col {
                let f = a[row][col] / a[col][col];
                for k in col..9 {
                    a[row][k] -= f * a[col][k];
                }
            }
        }
    }
    let h: Vec<f64> = (0..8).map(|i| a[i][8] / a[i][i]).collect();
    Some(Warp::Homography(DMat3::from_cols(
        DVec3::new(h[0], h[3], h[6]),
        DVec3::new(h[1], h[4], h[7]),
        DVec3::new(h[2], h[5], 1.0),
    )))
}

/// Where `method` samples the image inside `path` (layer space): its
/// center, or the centers of its quarters; and the size of each sample.
fn probes(path: &BezierPath, method: MaskMethod) -> (Vec<DVec2>, DVec2) {
    let (mut lo, mut hi) = (DVec2::splat(f64::MAX), DVec2::splat(f64::MIN));
    for v in &path.vertices {
        lo = lo.min(DVec2::from(*v));
        hi = hi.max(DVec2::from(*v));
    }
    let (center, size) = ((lo + hi) * 0.5, (hi - lo).max(DVec2::ONE));
    if method == MaskMethod::Position {
        return (
            vec![center],
            size.clamp(DVec2::splat(8.0), DVec2::splat(128.0)),
        );
    }
    let q = size * 0.25;
    (
        vec![
            center + DVec2::new(-q.x, -q.y),
            center + DVec2::new(q.x, -q.y),
            center + DVec2::new(q.x, q.y),
            center + DVec2::new(-q.x, q.y),
        ],
        (size * 0.5).clamp(DVec2::splat(8.0), DVec2::splat(96.0)),
    )
}

/// A sample below this match quality does not steer the mask.
const MIN_CONFIDENCE: f32 = 0.5;

impl Analysis<'_> {
    /// Follows `masks` (path at the start frame each) from the start frame in
    /// the analysis direction; `emit` gets every frame's paths, the start's
    /// first.
    pub(super) fn track_masks(
        &self,
        masks: &[(PrimPath, BezierPath)],
        method: MaskMethod,
        picture: &mut impl FnMut(Time) -> Result<Image, String>,
        mut emit: impl FnMut(Time, Vec<(PrimPath, BezierPath)>) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut t = self.start;
        if t < self.lo || t >= self.hi || t + self.stride < self.lo || t + self.stride >= self.hi {
            return Err("No frame in this direction".into());
        }
        let mut previous = picture(t)?;
        let mut paths: Vec<(PrimPath, BezierPath)> = masks.to_vec();
        let mut velocity = vec![DVec2::ZERO; paths.len()];
        emit(t, paths.clone())?;
        while !self.stop.load(Ordering::Relaxed) {
            let next = t + self.stride;
            if next < self.lo || next >= self.hi {
                break;
            }
            let image = picture(next)?;
            let limit = DVec2::new(
                f64::from(image.texture().width().max(2)),
                f64::from(image.texture().height().max(2)),
            );
            for ((_, path), v) in paths.iter_mut().zip(&mut velocity) {
                let (from, feature) = probes(path, method);
                let feature = feature.min(limit);
                let search = (feature + DVec2::splat(48.0) + feature * 0.5).min(limit);
                let grid = |p: DVec2| p.round().as_ivec2().to_array();
                let regions: Vec<Region<'_>> = from
                    .iter()
                    .map(|p| Region {
                        reference: previous.texture(),
                        picture: None,
                        field: previous.field,
                        center: grid(*p - previous.origin),
                        search_center: grid(*p + *v - image.origin),
                        feature: feature.round().as_uvec2().to_array(),
                        search: search.round().as_uvec2().to_array(),
                    })
                    .collect();
                let hits = self.gpu.matcher.analyze(
                    &self.gpu.gpu,
                    image.texture(),
                    &regions,
                    super::super::gpu::Options {
                        channel: 1,
                        subpixel: true,
                        field: image.field,
                        radius: 2,
                        enhance: 0,
                    },
                )?;
                let (mut src, mut dst) = (Vec::new(), Vec::new());
                for (p, hit) in from.iter().zip(&hits) {
                    if hit[2] < MIN_CONFIDENCE {
                        continue;
                    }
                    let reference = *p - previous.origin;
                    let fraction = reference - reference.round();
                    src.push(*p);
                    dst.push(
                        image.origin + DVec2::new(f64::from(hit[0]), f64::from(hit[1])) + fraction,
                    );
                }
                if let Some(warp) = fit(method, &src, &dst) {
                    *path = warp.path(path);
                    *v = dst.iter().zip(&src).map(|(d, s)| *d - *s).sum::<DVec2>()
                        / src.len() as f64;
                }
            }
            emit(next, paths.clone())?;
            t = next;
            previous = image;
            if self.single {
                break;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> BezierPath {
        BezierPath {
            vertices: vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]],
            in_tangents: vec![[0.0, 0.0], [0.0, -2.0], [0.0, 0.0], [0.0, 0.0]],
            out_tangents: vec![[2.0, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0]],
            closed: true,
            ..Default::default()
        }
    }

    fn close(a: [f64; 2], b: [f64; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6
    }

    #[test]
    fn each_method_fits_its_own_motion() {
        let from = [
            DVec2::new(0.0, 0.0),
            DVec2::new(10.0, 0.0),
            DVec2::new(10.0, 10.0),
            DVec2::new(0.0, 10.0),
        ];
        // Turned 90° about the origin, doubled, moved by (5, 7).
        let moved: Vec<DVec2> = from
            .iter()
            .map(|p| DVec2::new(-p.y, p.x) * 2.0 + DVec2::new(5.0, 7.0))
            .collect();
        let psr = fit(MaskMethod::PositionScaleRotation, &from, &moved).unwrap();
        let path = psr.path(&square());
        assert!(close(path.vertices[1], [5.0, 27.0]), "{path:?}");
        // The tangent turns and grows with the mask.
        assert!(close(path.out_tangents[0], [0.0, 4.0]), "{path:?}");
        // Position alone: only the mean displacement.
        let Warp::Affine(a) = fit(MaskMethod::Position, &from, &moved).unwrap() else {
            panic!()
        };
        assert_eq!(a.matrix2, DMat2::IDENTITY);
        // Rotation without scale keeps the size.
        let Warp::Affine(r) = fit(MaskMethod::PositionRotation, &from, &moved).unwrap() else {
            panic!()
        };
        assert!((r.matrix2.determinant() - 1.0).abs() < 1e-9);
        // Skew: a shear is reproduced exactly.
        let sheared: Vec<DVec2> = from
            .iter()
            .map(|p| DVec2::new(p.x + 0.5 * p.y, p.y))
            .collect();
        let skew = fit(MaskMethod::PositionScaleRotationSkew, &from, &sheared).unwrap();
        assert!(close(skew.point(from[2]).to_array(), [15.0, 10.0]));
        // Perspective: the four corners land exactly.
        let quad = [
            DVec2::new(1.0, 2.0),
            DVec2::new(12.0, 0.0),
            DVec2::new(9.0, 9.0),
            DVec2::new(0.0, 11.0),
        ];
        let h = fit(MaskMethod::Perspective, &from, &quad).unwrap();
        for (p, q) in from.iter().zip(&quad) {
            assert!(close(h.point(*p).to_array(), q.to_array()));
        }
        // Too few points: a lesser method, then none.
        assert!(matches!(
            fit(MaskMethod::Perspective, &from[..2], &moved[..2]),
            Some(Warp::Affine(_))
        ));
        assert!(fit(MaskMethod::Position, &[], &[]).is_none());
    }
}
