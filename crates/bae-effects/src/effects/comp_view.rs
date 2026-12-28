//! The comp's camera as the Cycore effects that draw in space look through it.
use bae_render::{
    EffectParams,
    camera::{Camera, Projection},
};

/// The comp's camera. A 3D layer has the comp's default one when no camera layer is on; `None`:
/// a 2D layer then, for which an effect has a view of its own.
pub(crate) fn camera(p: &EffectParams<'_>) -> Option<Camera> {
    let scene = p.scene?;
    let [width, height] = scene.size;
    let default =
        || (scene.default_camera).unwrap_or_else(|| Camera::default_for(width, height, 1.0));
    (scene.camera).or_else(|| p.layer_3d.then(default))
}

/// Its axes (right, down, away), each with where it stands along that axis of the comp from
/// the comp's middle, and its zoom: in layer pixels, the layer's middle where the comp's is
/// (AE 26.2.1, wherever the layer lies).
pub(crate) fn rows(p: &EffectParams<'_>) -> Option<[[f32; 4]; 4]> {
    let camera = camera(p)?;
    let [width, height] = p.scene?.size;
    if camera.projection != Projection::Perspective {
        return None;
    }
    let from = [f64::from(width) * 0.5, f64::from(height) * 0.5, 0.0];
    let at = camera.world.w_axis.truncate().to_array();
    let row = |axis: glam::DVec4, i: usize| {
        let [x, y, z] = axis.truncate().normalize_or_zero().to_array();
        [x, y, z, at[i] - from[i]].map(|v| v as f32)
    };
    let world = &camera.world;
    Some([
        row(world.x_axis, 0),
        row(world.y_axis, 1),
        row(world.z_axis, 2),
        [camera.zoom as f32, 0.0, 0.0, 0.0],
    ])
}

/// The comp's first light, from the layer's middle, where the comp's is for it as for the
/// camera, and its colour times its intensity.
pub(crate) fn first_light(p: &EffectParams<'_>) -> Option<(glam::DVec3, [f32; 3])> {
    let scene = p.scene?;
    let light = scene.layer_light?;
    let [width, height] = scene.size.map(f64::from);
    let at = light.position() - glam::DVec3::new(width * 0.5, height * 0.5, 0.0);
    Some((at, light.color.map(|v| v * light.intensity * 0.01)))
}
