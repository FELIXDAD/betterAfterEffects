//! AEGP Math Suite: matrices of four rows of four, whose last row moves (a point is a row on the
//! left of them), put together and taken apart as After Effects 26.2.1 does: measured there with
//! a plug-in of ours.

use super::{bad, ok};
use after_effects_sys as ae;

type Matrix = [[f64; 4]; 4];

/// What AE answers for a matrix it cannot take apart: one with a perspective, or without a last
/// number to divide by.
const NOT_ONE: ae::A_Err = 4360;

fn product(a: &Matrix, b: &Matrix) -> Matrix {
    [0, 1, 2, 3].map(|i| [0, 1, 2, 3].map(|j| (0..4).map(|k| a[i][k] * b[k][j]).sum()))
}

/// A matrix of the plane as one of space. (Its last column is not looked at.)
fn widened(m: &[[f64; 3]; 3]) -> Matrix {
    [
        [m[0][0], m[0][1], 0.0, 0.0],
        [m[1][0], m[1][1], 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [m[2][0], m[2][1], 0.0, 1.0],
    ]
}

/// The position, the scale, the shears (y along x, z along x, z along y, in the matrix's own
/// lengths) and the angles around x, y and z in radians, turned around z first. A mirrored
/// matrix has all three scales below 0.
fn taken_apart(m: &Matrix) -> Option<[[f64; 3]; 4]> {
    let last = m[3][3];
    if last == 0.0 || m[..3].iter().any(|row| row[3] != 0.0) {
        return None;
    }
    let [x, y, z, position] = m.map(|[x, y, z, _]| [x / last, y / last, z / last]);
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let without = |a: [f64; 3], along: [f64; 3], by: f64| [0, 1, 2].map(|i| a[i] - by * along[i]);
    let unit = |a: [f64; 3]| {
        let length = dot(a, a).sqrt();
        let by = if length == 0.0 { 1.0 } else { length };
        (length, a.map(|v| v / by))
    };
    let (sx, mut x) = unit(x);
    let xy = dot(x, y);
    let (sy, mut y) = unit(without(y, x, xy));
    let xz = dot(x, z);
    let z = without(z, x, xz);
    let yz = dot(y, z);
    let (sz, mut z) = unit(without(z, y, yz));
    let mut scale = [sx, sy, sz];
    let across = [
        y[1] * z[2] - y[2] * z[1],
        y[2] * z[0] - y[0] * z[2],
        y[0] * z[1] - y[1] * z[0],
    ];
    if dot(x, across) < 0.0 {
        for row in [&mut scale, &mut x, &mut y, &mut z] {
            *row = row.map(|v| -v);
        }
    }
    let around_y = z[0].clamp(-1.0, 1.0).asin();
    let turned = match around_y.cos() > 1e-9 {
        true => [(-z[1]).atan2(z[2]), around_y, (-y[0]).atan2(x[0])],
        // Straight up or down x and z turn the same way: it is all z's.
        false => [0.0, around_y, x[1].atan2(y[1])],
    };
    Some([position, scale, [xy, xz, yz], turned])
}

unsafe extern "C" fn identity(out: *mut ae::A_Matrix4) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let Some(out) = (unsafe { out.as_mut() }) else {
        return bad();
    };
    out.mat = [0, 1, 2, 3].map(|i| [0, 1, 2, 3].map(|j| f64::from(u8::from(i == j))));
    ok()
}

unsafe extern "C" fn multiply(
    a: *const ae::A_Matrix4,
    b: *const ae::A_Matrix4,
    out: *mut ae::A_Matrix4,
) -> ae::A_Err {
    // SAFETY: the plug-in's matrices, the result may be one of them.
    let (Some(a), Some(b)) = (unsafe { (a.as_ref().copied(), b.as_ref().copied()) }) else {
        return bad();
    };
    // SAFETY: as above.
    let Some(out) = (unsafe { out.as_mut() }) else {
        return bad();
    };
    out.mat = product(&a.mat, &b.mat);
    ok()
}

unsafe extern "C" fn from_three(a: *const ae::A_Matrix3, out: *mut ae::A_Matrix4) -> ae::A_Err {
    // SAFETY: the plug-in's matrix and out value.
    match unsafe { (a.as_ref(), out.as_mut()) } {
        (Some(a), Some(out)) => {
            out.mat = widened(&a.mat);
            ok()
        }
        _ => bad(),
    }
}

unsafe extern "C" fn multiply_three(
    a: *const ae::A_Matrix4,
    b: *const ae::A_Matrix3,
    out: *mut ae::A_Matrix4,
) -> ae::A_Err {
    // SAFETY: the plug-in's matrices, the result may be the first.
    let (Some(a), Some(b)) = (unsafe { (a.as_ref().copied(), b.as_ref()) }) else {
        return bad();
    };
    // SAFETY: as above.
    let Some(out) = (unsafe { out.as_mut() }) else {
        return bad();
    };
    out.mat = product(&a.mat, &widened(&b.mat));
    ok()
}

unsafe extern "C" fn decompose(
    a: *const ae::A_Matrix4,
    position: *mut ae::A_FloatPoint3,
    scale: *mut ae::A_FloatPoint3,
    shear: *mut ae::A_FloatPoint3,
    turned: *mut ae::A_FloatPoint3,
) -> ae::A_Err {
    // SAFETY: the plug-in's matrix.
    let Some(a) = (unsafe { a.as_ref() }) else {
        return bad();
    };
    let Some(parts) = taken_apart(&a.mat) else {
        return crate::gaps::refused(NOT_ONE);
    };
    for (out, [x, y, z]) in [position, scale, shear, turned].into_iter().zip(parts) {
        // SAFETY: the plug-in's out values.
        if let Some(out) = unsafe { out.as_mut() } {
            *out = ae::A_FloatPoint3 { x, y, z };
        }
    }
    ok()
}

pub(super) static SUITE: ae::AEGP_MathSuite1 = ae::AEGP_MathSuite1 {
    AEGP_IdentityMatrix4: Some(identity),
    AEGP_MultiplyMatrix4: Some(multiply),
    AEGP_Matrix3ToMatrix4: Some(from_three),
    AEGP_MultiplyMatrix4by3: Some(multiply_three),
    AEGP_MatrixDecompose4: Some(decompose),
};

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: &[f64], b: &[f64]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9)
    }

    /// Matrices and what After Effects 26.2.1 makes of them: position, scale, shear, rotation.
    /// (Of 31 that were asked, those that say most.)
    #[test]
    fn matrices_come_apart_as_in_after_effects() {
        #[allow(clippy::approx_constant)]
        let measured: [(Matrix, [[f64; 3]; 4]); 7] = [
            // s shear x y z t
            (
                [
                    [1.32682789634, 1.11334079845, -1.0, 0.0],
                    [-1.22004019087, 2.65630951654, 0.738594398178, 0.0],
                    [2.28218327076, 1.60109470428, 3.21062848467, 0.0],
                    [1.0, 2.0, 3.0, 1.0],
                ],
                [
                    [1.0, 2.0, 3.0],
                    [2.0, 3.0, 4.0],
                    [0.3, 0.8, 1.2],
                    [-0.0491234742566, 0.618445721692, 0.619404925248],
                ],
            ),
            // mirrored x z30
            (
                [
                    [-1.73205080757, -1.0, 0.0, 0.0],
                    [-0.5, 0.866025403784, 0.0, 0.0],
                    [0.0, 0.0, 1.0, 0.0],
                    [0.0, 0.0, 0.0, 1.0],
                ],
                [
                    [0.0, 0.0, 0.0],
                    [-2.0, -1.0, -1.0],
                    [0.0, 0.0, 0.0],
                    [3.14159265359, 0.0, -0.523598775598],
                ],
            ),
            // y-90 x20
            (
                [
                    [0.0, -0.342020143326, 0.939692620786, 0.0],
                    [0.0, 0.939692620786, 0.342020143326, 0.0],
                    [-1.0, 0.0, 0.0, 0.0],
                    [0.0, 0.0, 0.0, 1.0],
                ],
                [
                    [0.0, 0.0, 0.0],
                    [1.0, 1.0, 1.0],
                    [0.0, 0.0, 0.0],
                    [0.0, -1.57079632679, -0.349065850399],
                ],
            ),
            // y120
            (
                [
                    [-0.5, 0.0, -0.866025403784, 0.0],
                    [0.0, 1.0, 0.0, 0.0],
                    [0.866025403784, 0.0, -0.5, 0.0],
                    [0.0, 0.0, 0.0, 1.0],
                ],
                [
                    [0.0, 0.0, 0.0],
                    [1.0, 1.0, 1.0],
                    [0.0, 0.0, 0.0],
                    [-3.14159265359, 1.0471975512, -3.14159265359],
                ],
            ),
            // flat
            (
                [
                    [1.0, 0.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0, 0.0],
                    [0.0, 0.0, 0.0, 0.0],
                    [0.0, 0.0, 0.0, 1.0],
                ],
                [
                    [0.0, 0.0, 0.0],
                    [1.0, 1.0, 0.0],
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 0.0],
                ],
            ),
            // w2
            (
                [
                    [0.866025403784, 0.5, 0.0, 0.0],
                    [-0.5, 0.866025403784, 0.0, 0.0],
                    [0.0, 0.0, 1.0, 0.0],
                    [4.0, 6.0, 8.0, 2.0],
                ],
                [
                    [2.0, 3.0, 4.0],
                    [0.5, 0.5, 0.5],
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 0.523598775598],
                ],
            ),
            // mixed
            (
                [
                    [1.0, 2.0, 3.0, 0.0],
                    [-2.0, 0.5, 1.0, 0.0],
                    [0.3, -1.0, 2.0, 0.0],
                    [7.0, 8.0, 9.0, 1.0],
                ],
                [
                    [7.0, 8.0, 9.0],
                    [3.74165738677, 2.22806770864, 1.93722526481],
                    [0.534522483825, 1.14922334022, 0.128234112728],
                    [0.999458846961, 0.060012029562, 1.29974634817],
                ],
            ),
        ];
        for (m, ae) in measured {
            let mut out = [ae::A_FloatPoint3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            }; 4];
            let [position, scale, shear, turned] = out.each_mut().map(std::ptr::from_mut);
            let m = ae::A_Matrix4 { mat: m };
            // SAFETY: a matrix and four values of this function.
            let error = unsafe { decompose(&raw const m, position, scale, shear, turned) };
            assert_eq!(error, 0);
            let got = out.map(|p| [p.x, p.y, p.z]);
            assert!(
                near(got.as_flattened(), ae.as_flattened()),
                "{m:?}: {got:?}, AE {ae:?}"
            );
        }
        let mut perspective = measured[0].0;
        perspective[0][3] = 0.1;
        assert_eq!(taken_apart(&perspective), None);
        assert_eq!(taken_apart(&[[0.0; 4]; 4]), None);
    }

    #[test]
    fn matrices_of_the_plane_are_widened() {
        let plane = [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 10.0]];
        let wide = [
            [1.0, 2.0, 0.0, 0.0],
            [4.0, 5.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [7.0, 8.0, 0.0, 1.0],
        ];
        assert_eq!(widened(&plane), wide);
        let moved = [
            [2.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [3.0, -4.0, 5.0, 1.0],
        ];
        let both = [
            [2.0, 4.0, 0.0, 0.0],
            [4.0, 5.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [-6.0, -6.0, 5.0, 1.0],
        ];
        assert_eq!(product(&moved, &wide), both);
    }
}
