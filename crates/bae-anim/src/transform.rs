//! Layer transform math (AE-ANI-013 … AE-ANI-022).
//!
//! AE coordinates: +x right, +y down, +z away from the viewer; column vectors; angles
//! in degrees; scale and opacity in percent. Everything is `f64` (comps can be large);
//! the renderer converts to `f32` when uploading.

use glam::{DMat3, DMat4, DQuat, DVec3, DVec4};
use serde::Serialize;

/// Evaluated transform group of a layer, in AE units.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Transform {
    pub anchor_point: DVec3,
    /// In the parent's layer space (comp space without a parent).
    pub position: DVec3,
    /// Percent.
    pub scale: DVec3,
    /// 3D only, degrees.
    pub orientation: DVec3,
    /// X, Y and Z rotation in degrees. 2D layers only use `z`.
    pub rotation: DVec3,
    /// Percent, 0–100.
    pub opacity: f64,
    /// Extra rotation from auto-orient, applied outside Orientation/Rotation (identity
    /// unless the layer's Auto-Orient option is on).
    pub auto_orient: AutoOrientRotation,
}

/// The automatic rotation `L` of AE-ANI-018 … AE-ANI-022.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub enum AutoOrientRotation {
    #[default]
    None,
    /// 2D Orient Along Path: degrees added to Z rotation.
    Angle(f64),
    /// 3D: `Ry(yaw) * Rx(pitch)` in degrees, turning local +z towards a direction
    /// without roll (along path, towards the point of interest or the camera).
    YawPitch { yaw: f64, pitch: f64 },
    /// The same direction and upright, but in the comp, under a parent that turns.
    Turn(DQuat),
}

impl Default for Transform {
    fn default() -> Self {
        Transform {
            anchor_point: DVec3::ZERO,
            position: DVec3::ZERO,
            scale: DVec3::splat(100.0),
            orientation: DVec3::ZERO,
            rotation: DVec3::ZERO,
            opacity: 100.0,
            auto_orient: AutoOrientRotation::None,
        }
    }
}

impl AutoOrientRotation {
    fn matrix(self) -> DMat4 {
        match self {
            AutoOrientRotation::None | AutoOrientRotation::Angle(_) => DMat4::IDENTITY,
            AutoOrientRotation::YawPitch { yaw, pitch } => {
                DMat4::from_rotation_y(yaw.to_radians())
                    * DMat4::from_rotation_x(pitch.to_radians())
            }
            AutoOrientRotation::Turn(by) => DMat4::from_quat(by),
        }
    }
}

impl Transform {
    /// Layer space → parent space.
    ///
    /// 2D: `T(p) · Rz(rotation + auto) · S(s) · T(-a)` with z untouched (AE-ANI-013).
    /// 3D: `T(p) · L · Rx·Ry·Rz(orientation) · Rx·Ry·Rz(rotation) · S(s) · T(-a)`
    /// (AE-ANI-014).
    pub fn matrix(&self, three_d: bool) -> DMat4 {
        if !three_d {
            let extra = match self.auto_orient {
                AutoOrientRotation::Angle(a) => a,
                _ => 0.0,
            };
            // T(p) · Rz · S · T(-a), written out (four 4×4 products per layer
            // and frame otherwise).
            let p = self.position;
            let a = self.anchor_point;
            let (sin, cos) = (self.rotation.z + extra).to_radians().sin_cos();
            let (sx, sy) = (self.scale.x / 100.0, self.scale.y / 100.0);
            let x = DVec4::new(cos * sx, sin * sx, 0.0, 0.0);
            let y = DVec4::new(-sin * sy, cos * sy, 0.0, 0.0);
            return DMat4::from_cols(
                x,
                y,
                DVec4::Z,
                DVec4::new(
                    p.x - x.x * a.x - y.x * a.y,
                    p.y - x.y * a.x - y.y * a.y,
                    0.0,
                    1.0,
                ),
            );
        }
        DMat4::from_translation(self.position)
            * self.auto_orient.matrix()
            * xyz_rotation(self.orientation)
            * xyz_rotation(self.rotation)
            * DMat4::from_scale(self.scale / 100.0)
            * DMat4::from_translation(-self.anchor_point)
    }

    /// Cameras and lights: `T(p) · L · Or · Rot`, no scale or anchor (AE-ANI-014).
    pub fn camera_matrix(&self) -> DMat4 {
        DMat4::from_translation(self.position)
            * self.auto_orient.matrix()
            * xyz_rotation(self.orientation)
            * xyz_rotation(self.rotation)
    }
}

/// AE's camera for a comp without a camera layer (AE-CMP-403): the
/// [`default_camera_zoom`](crate::default_camera_zoom) (2666.67 for 1920 ×
/// 1080, and for 1440 × 1080 at 4:3 pixels) at `(W/2, H/2, −zoom)` looking
/// along +z, so z = 0 shows as in 2D. Camera space → comp space, and the zoom.
pub fn default_camera(width: u32, height: u32, pixel_aspect: f64) -> (DMat4, f64) {
    let zoom = crate::default_camera_zoom(width, pixel_aspect);
    let position = DVec3::new(f64::from(width) / 2.0, f64::from(height) / 2.0, -zoom);
    (DMat4::from_translation(position), zoom)
}

/// `Rx(x) · Ry(y) · Rz(z)`: Z is applied first, then Y, then X.
fn xyz_rotation(r: DVec3) -> DMat4 {
    DMat4::from_rotation_x(r.x.to_radians())
        * DMat4::from_rotation_y(r.y.to_radians())
        * DMat4::from_rotation_z(r.z.to_radians())
}

/// The angle of the shortest turn from orientation `a` to `b`, in degrees.
pub fn turn_angle(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d = angles_quat(a).inverse() * angles_quat(b);
    2.0 * d.xyz().length().atan2(d.w.abs()).to_degrees()
}

/// `Rx · Ry · Rz` of angles in degrees.
fn angles_quat(v: [f64; 3]) -> DQuat {
    let [x, y, z] = v.map(f64::to_radians);
    DQuat::from_euler(glam::EulerRot::XYZ, x, y, z)
}

/// The orientation `p` of the shortest way from `a` to `b` (degrees), as AE
/// gives its angles: each in 0–360, X and Z of a layer turned past Y = ±90
/// flipped by 180, and all of the turn in Z at ±90 (AE 26.2, AE-ANI-057).
pub(crate) fn turn_between(a: [f64; 3], b: [f64; 3], p: f64) -> [f64; 3] {
    let m = DMat3::from_quat(angles_quat(a).slerp(angles_quat(b), p));
    let y = m.z_axis.x.clamp(-1.0, 1.0);
    let (x, z) = match y.abs() > 1.0 - 1e-12 {
        true => (0.0, m.x_axis.y.atan2(m.y_axis.y)),
        false => (
            (-m.z_axis.y).atan2(m.z_axis.z),
            (-m.y_axis.x).atan2(m.x_axis.x),
        ),
    };
    [x, y.asin(), z].map(|v| {
        let v = v.to_degrees().rem_euclid(360.0);
        if v < 360.0 { v } else { 0.0 }
    })
}

/// [`look_along`] `d`, a direction in the comp, for a layer whose parent's space
/// is `parent`: what the parent turns is taken back (AE-ANI-021).
pub(crate) fn look_along_in_comp(d: DVec3, parent: DMat4) -> AutoOrientRotation {
    let m = DMat3::from_mat4(parent);
    let x = m.x_axis.normalize_or_zero();
    let y = (m.y_axis - x * x.dot(m.y_axis)).normalize_or_zero();
    let turned = DMat3::from_cols(x, y, x.cross(y));
    match look_along(d) {
        AutoOrientRotation::None => AutoOrientRotation::None,
        _ if turned.determinant() < 0.5 => AutoOrientRotation::None,
        turn => {
            let turn = turned.transpose() * DMat3::from_mat4(turn.matrix());
            AutoOrientRotation::Turn(DQuat::from_mat3(&turn))
        }
    }
}

/// Yaw/pitch that turn local +z towards `d` without roll (AE-ANI-020/022).
pub(crate) fn look_along(d: DVec3) -> AutoOrientRotation {
    if d.length_squared() < 1e-24 {
        return AutoOrientRotation::None;
    }
    let horiz = d.x.hypot(d.z);
    let yaw = if horiz < 1e-12 { 0.0 } else { d.x.atan2(d.z) };
    let pitch = (-d.y).atan2(horiz);
    AutoOrientRotation::YawPitch {
        yaw: yaw.to_degrees(),
        pitch: pitch.to_degrees(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: DVec3, b: DVec3) {
        assert!((a - b).length() < 1e-9, "{a} != {b}");
    }

    #[test]
    fn spec_2d_vectors() {
        // AE-ANI-013 test vectors.
        let t = Transform {
            anchor_point: DVec3::new(50.0, 50.0, 0.0),
            position: DVec3::new(960.0, 540.0, 0.0),
            rotation: DVec3::new(0.0, 0.0, 90.0),
            ..Default::default()
        };
        close(
            t.matrix(false)
                .transform_point3(DVec3::new(100.0, 50.0, 0.0)),
            DVec3::new(960.0, 590.0, 0.0),
        );
        let t = Transform {
            scale: DVec3::new(200.0, 50.0, 100.0),
            rotation: DVec3::ZERO,
            ..t
        };
        close(
            t.matrix(false).transform_point3(DVec3::ZERO),
            DVec3::new(860.0, 515.0, 0.0),
        );
    }

    #[test]
    fn spec_3d_signs() {
        // AE-ANI-014 sign checks.
        let rx = Transform {
            rotation: DVec3::new(90.0, 0.0, 0.0),
            ..Default::default()
        };
        close(
            rx.matrix(true)
                .transform_point3(DVec3::new(0.0, -50.0, 0.0)),
            DVec3::new(0.0, 0.0, -50.0),
        );
        let ry = Transform {
            rotation: DVec3::new(0.0, 90.0, 0.0),
            ..Default::default()
        };
        close(
            ry.matrix(true).transform_point3(DVec3::new(50.0, 0.0, 0.0)),
            DVec3::new(0.0, 0.0, -50.0),
        );
        let rz = Transform {
            rotation: DVec3::new(0.0, 0.0, 90.0),
            ..Default::default()
        };
        close(
            rz.matrix(true).transform_point3(DVec3::new(50.0, 0.0, 0.0)),
            DVec3::new(0.0, 50.0, 0.0),
        );
    }

    #[test]
    fn flat_3d_equals_2d() {
        let t = Transform {
            anchor_point: DVec3::new(10.0, 20.0, 0.0),
            position: DVec3::new(300.0, 200.0, 0.0),
            scale: DVec3::new(150.0, 80.0, 100.0),
            rotation: DVec3::new(0.0, 0.0, 33.0),
            ..Default::default()
        };
        assert!(t.matrix(true).abs_diff_eq(t.matrix(false), 1e-12));
    }

    #[test]
    fn default_camera_looks_down_z() {
        assert_eq!(
            look_along(DVec3::new(0.0, 0.0, 1.0)),
            AutoOrientRotation::YawPitch {
                yaw: 0.0,
                pitch: 0.0
            }
        );
        // Looking right: +z turns to +x.
        let AutoOrientRotation::YawPitch { yaw, pitch } = look_along(DVec3::X) else {
            panic!()
        };
        assert!((yaw - 90.0).abs() < 1e-12 && pitch.abs() < 1e-12);
    }
}
