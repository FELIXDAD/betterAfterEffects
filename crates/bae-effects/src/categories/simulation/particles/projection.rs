use bae_render::camera::{Camera, Projection};
use glam::{DAffine2, DMat4, DVec2, DVec3, DVec4};

/// Projects full-resolution particle positions to homogeneous layer pixels for
/// both the GPU sprites and the composition viewer. Positions start at the
/// layer's top-left content bound. Divide x and y by w after near-plane clipping.
pub fn particle_world_projection(size: DVec2, param: impl Fn(u32) -> f64) -> DMat4 {
    let center = size * 0.5;
    let focal = center.x / (param(37).to_radians() * 0.5).tan().max(0.01);
    let camera = DMat4::from_rotation_z(param(36).to_radians())
        * DMat4::from_rotation_x(param(34).to_radians())
        * DMat4::from_rotation_y(param(35).to_radians())
        * DMat4::from_translation(-center.extend(0.));
    // At Distance 1 the producer's plane is as large as the layer whatever the field of
    // view; more goes back by layer widths (AE 26.2.1).
    let depth = (focal + (param(33) - 1.) * size.x).max(0.01 * focal);
    // z carries the internal focal length for sprite sizing. A composition
    // camera sizes sprites using its projected layer-space x axis instead.
    DMat4::from_cols(
        DVec4::X * focal,
        DVec4::Y * focal,
        DVec4::new(center.x, center.y, 0., 1.),
        DVec4::new(center.x * depth, center.y * depth, focal, depth),
    ) * camera
}

/// The same through the comp's camera, for which the layer's middle is where the comp's is,
/// wherever the layer lies (AE 26.2.1). `origin`: of the content bound, of size `size`.
pub fn particle_world_scene_projection(
    camera: Camera,
    comp_size: DVec2,
    origin: DVec2,
    size: DVec2,
) -> DMat4 {
    let placement = DAffine2::from_translation((comp_size - size) * 0.5 - origin);
    particle_scene_projection(camera, comp_size, placement, origin)
}

/// Projects particles through the active composition camera into layer pixels.
pub(crate) fn particle_scene_projection(
    camera: Camera,
    comp_size: DVec2,
    placement: DAffine2,
    origin: DVec2,
) -> DMat4 {
    let view = camera.view();
    let inverse = placement.inverse();
    let center = comp_size * 0.5;
    let project = |v: DVec3| {
        let xy = placement.transform_point2(v.truncate() + origin);
        let p = view.transform_point3(xy.extend(v.z));
        let (w, zoom) = match camera.projection {
            Projection::Perspective => (p.z, camera.zoom),
            Projection::Orthographic { scale } => (1., scale),
        };
        let xy = inverse.matrix2 * (p.truncate() * zoom + center * w)
            + (inverse.translation - origin) * w;
        DVec4::new(xy.x, xy.y, 0., w)
    };
    let base = project(DVec3::ZERO);
    DMat4::from_cols(
        project(DVec3::X) - base,
        project(DVec3::Y) - base,
        project(DVec3::Z) - base,
        base,
    )
}
