//! A comp's default camera: what 3D layers are seen through while no camera
//! layer is on. AE keeps one with every comp, a hidden camera layer with all a
//! camera layer has (`DLay` in an `.aep`; measured in AE 26.2.1: with a camera
//! layer's settings in it, the comp looks as with that layer). It is AE's own
//! for the comp's size ([`crate::default_camera`]) until the comp is resized,
//! which leaves its zoom, or the user turns or sets it.

use bae_model::schema::{DEFAULT_CAMERA, default_camera_attr};
use bae_model::{PrimView, Value};
use glam::DVec3;

use crate::eval::{SquarePixels, comp_size};
use crate::evaluated::{CameraState, Iris};
use crate::schema::{self, camera as cam, transform as tr};
use crate::transform::{AutoOrientRotation, Transform, look_along};

/// AE's aperture for a new camera, in pixels whatever the comp's size.
const APERTURE: f64 = 25.309_336_332_958_4;

/// The default camera `comp` keeps; `None`: AE's own for its size.
pub fn kept_camera(comp: &PrimView<'_>) -> Option<CameraState> {
    if !(comp.attr_names().iter()).any(|name| name.starts_with(DEFAULT_CAMERA)) {
        return None;
    }
    let value = |attr: &str| comp.value(&default_camera_attr(attr)?);
    let number = |attr: &str, own: f64| {
        let v = value(attr).and_then(Value::as_f64);
        v.filter(|v| v.is_finite()).unwrap_or(own)
    };
    let point = |attr: &str, own: DVec3| match value(attr) {
        Some(Value::Vec3(v)) if v.iter().all(|v| v.is_finite()) => DVec3::from_array(*v),
        _ => own,
    };
    let (width, height) = comp_size(comp);
    let aspect = comp.value(schema::comp::PIXEL_ASPECT);
    let pixel_aspect = aspect.and_then(Value::as_f64).unwrap_or(1.0);
    let of_size = crate::default_camera_zoom(width, pixel_aspect);
    let zoom = number(cam::ZOOM, of_size).max(1.0);
    let middle = DVec3::new(f64::from(width) / 2.0, f64::from(height) / 2.0, 0.0);
    // (Without a place of its own it stands its zoom in front of the comp, not the size's.)
    let position = point(tr::POSITION, middle - DVec3::Z * zoom);
    let point_of_interest = point(tr::POINT_OF_INTEREST, middle);
    let two_node = value(cam::TYPE).and_then(Value::as_str) != Some("one_node");
    let square = SquarePixels::of_comp(pixel_aspect);
    let tf = Transform {
        position,
        orientation: point(tr::ORIENTATION, DVec3::ZERO),
        rotation: DVec3::new(
            number(tr::ROTATION_X, 0.0),
            number(tr::ROTATION_Y, 0.0),
            number(tr::ROTATION, 0.0),
        ),
        auto_orient: match two_node {
            true => look_along(square.dir(point_of_interest - position)),
            false => AutoOrientRotation::None,
        },
        ..Transform::default()
    };
    let iris = Iris::default();
    Some(CameraState {
        two_node,
        zoom,
        depth_of_field: value(cam::DEPTH_OF_FIELD).and_then(Value::as_bool) == Some(true),
        focus_distance: number(cam::FOCUS_DISTANCE, of_size),
        aperture: number(cam::APERTURE, APERTURE),
        blur_level: number(cam::BLUR_LEVEL, 100.0),
        iris: Iris {
            shape: number(cam::IRIS_SHAPE, f64::from(iris.shape))
                .round()
                .clamp(1.0, 10.0) as u32,
            rotation: number(cam::IRIS_ROTATION, iris.rotation),
            roundness: number(cam::IRIS_ROUNDNESS, iris.roundness),
            aspect_ratio: number(cam::IRIS_ASPECT_RATIO, iris.aspect_ratio),
            diffraction_fringe: number(cam::IRIS_DIFFRACTION_FRINGE, iris.diffraction_fringe),
            highlight_gain: number(cam::HIGHLIGHT_GAIN, iris.highlight_gain),
            highlight_threshold: number(cam::HIGHLIGHT_THRESHOLD, iris.highlight_threshold),
            highlight_saturation: number(cam::HIGHLIGHT_SATURATION, iris.highlight_saturation),
        },
        point_of_interest,
        world_matrix: square.matrix(&tf, tf.camera_matrix(), true),
    })
}
