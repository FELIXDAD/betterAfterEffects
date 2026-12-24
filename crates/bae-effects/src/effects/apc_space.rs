//! The space Card Wipe has in common with Card Dance and Shatter: a layer in the plane z = 0,
//! z going away from the viewer, seen by a camera of the effect's own, by four corners or by
//! the comp's camera.
use super::comp_view;
use crate::params::Params;
use glam::{DMat3, DVec2, DVec3, EulerRot};

/// How the layer is seen.
#[derive(Clone, Copy)]
pub(crate) struct Lens {
    /// From the layer's unit square to where it is seen, in pixels, times how far away.
    pub plane: DMat3,
    /// Where it is seen from, in pixels from the layer's corner; in front of it z is
    /// negative.
    pub eye: DVec3,
}

/// Map the unit square to four screen-space corners. The third coordinate is
/// retained through inversion so texture coordinates stay projectively correct.
fn corners(q: [DVec2; 4]) -> DMat3 {
    let [a, b, c, d] = q;
    let residual = a - b - c + d;
    let m = glam::DMat2::from_cols(b - d, c - d);
    let g = if m.determinant().abs() < 1e-12 {
        DVec2::ZERO
    } else {
        m.inverse() * residual
    };
    DMat3::from_cols(
        (b - a + g.x * b).extend(g.x),
        (c - a + g.y * c).extend(g.y),
        a.extend(1.),
    )
}

/// Where a layer is seen from, from its middle, whose corners are seen through `plane` by a
/// lens of `focal` pixels: the axis away from the layer is square to its two others, and as
/// long as the longer one. (AE 26.2.1, whose own axis was within 1.5 % of that for five of
/// six sets of corners, 7 % for the sixth, a layer that is only scaled and out of shape.)
/// `auto`: by the lens that shows the layer's sides square to each other.
fn pinned_eye(plane: DMat3, size: DVec2, focal: f64, auto: bool) -> Option<DVec3> {
    let m = from_middle(plane, size);
    let square = -m.x_axis.truncate().dot(m.y_axis.truncate()) / (m.x_axis.z * m.y_axis.z);
    let focal = match auto && square.is_finite() && square > 0. {
        true => square.sqrt(),
        false => focal,
    };
    let [x, y, o] = [m.x_axis, m.y_axis, m.z_axis].map(|v| DVec3::new(v.x, v.y, v.z * focal));
    let away = x.cross(y).normalize_or_zero() * x.length().max(y.length());
    let axes = DMat3::from_cols(x, y, away);
    if axes.determinant().abs() < 1e-12 {
        return None;
    }
    let eye = axes.inverse() * -o;
    (eye.is_finite() && eye.z != 0.).then_some(eye)
}

/// `plane` for a point in pixels from the layer's middle, to where it is seen from there.
fn from_middle(plane: DMat3, size: DVec2) -> DMat3 {
    DMat3::from_translation(size * -0.5)
        * plane
        * DMat3::from_translation(DVec2::splat(0.5))
        * DMat3::from_diagonal((1. / size).extend(1.))
}

/// `first`: the id of the Camera System menu; the parameters after it are the same in all
/// three. `size` of the layer in pixels, `scale` of them to one of the layer's, `point` a
/// point among them. `None`: a 2D layer looks through the camera of a comp that has none,
/// and nothing shows (AE 26.2.1).
pub(crate) fn lens(
    v: Params<'_>,
    first: u32,
    size: DVec2,
    scale: f64,
    point: impl Fn(u32) -> DVec2,
) -> Option<Lens> {
    let id = |after: u32| first + after;
    let middle = (size * 0.5).extend(0.);
    let (plane, eye) = match v.popup(id(0)) {
        2 => {
            let plane = corners([16, 18, 20, 22].map(|after| point(id(after))));
            let focal = size.x * v.f(id(26)) / 35.;
            let eye = pinned_eye(plane, size, focal, v.f(id(24)) > 0.5);
            let straight = DVec3::NEG_Z * focal;
            (plane, middle + eye.unwrap_or(straight))
        }
        3 => {
            // The layer lies in the comp's middle for it.
            let [right, down, away, zoom] = comp_view::rows(v.p)?;
            let rows = [right, down, away].map(|row| row.map(f64::from));
            let axes = rows.map(|[x, y, z, _]| DVec3::new(x, y, z));
            let at = DVec3::from_array(rows.map(|row| row[3])) * scale;
            let focal = f64::from(zoom[0]) * scale;
            let seen = |p: DVec3| {
                let p = DVec3::from_array(axes.map(|axis| axis.dot(p)));
                (p.truncate() * focal + middle.truncate() * p.z).extend(p.z)
            };
            let columns = [DVec3::X * size.x, DVec3::Y * size.y, -middle - at];
            let [x, y, o] = columns.map(seen);
            (DMat3::from_cols(x, y, o), middle + at)
        }
        _ => {
            // As AE 26.2.1: the rotation named first in the menu comes first, and Z
            // turns the other way. The camera moves, Z Position widths of the layer
            // away; in the second half of the menu it is also what turns.
            let order = v.popup(id(14)) - 1;
            let (x, y, z) = (id(2), id(4), id(6));
            let (axes, angles) = match order % 6 {
                1 => (EulerRot::YZX, [y, z, x]),
                2 => (EulerRot::ZXY, [z, x, y]),
                3 => (EulerRot::XZY, [x, z, y]),
                4 => (EulerRot::YXZ, [y, x, z]),
                5 => (EulerRot::XYZ, [x, y, z]),
                _ => (EulerRot::ZYX, [z, y, x]),
            };
            let turn = |id| if id == z { -v.f(id) } else { v.f(id) };
            let [a, b, c] = angles.map(|id| turn(id).to_radians());
            let rot = DMat3::from_euler(axes, a, b, c);
            let focal = size.x * v.f(id(12)) / 35.;
            let pan = point(id(8)) - middle.truncate();
            let away = (-pan).extend(size.x * v.f(id(10)));
            let (origin, eye) = if order < 6 {
                (rot * -middle + away, middle - rot.transpose() * away)
            } else {
                (rot * (away - middle), middle - away)
            };
            let seen = |p: DVec3| (p.truncate() * focal + middle.truncate() * p.z).extend(p.z);
            let [x, y, o] = [rot.x_axis * size.x, rot.y_axis * size.y, origin].map(seen);
            (DMat3::from_cols(x, y, o), eye)
        }
    };
    Some(Lens { plane, eye })
}
