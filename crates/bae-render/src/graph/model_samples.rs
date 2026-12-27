//! Resolve a 3D group at each shutter / aperture sample before averaging.
//! Each sample has its own visibility, including model-plane intersections,
//! transparent surfaces and shadow casters. Ordinary frames take one pass.

use super::*;
use crate::camera::{Camera, Projection};
use crate::request::RenderPurpose;
use glam::DVec3;

impl Builder<'_, '_> {
    pub(super) fn mesh_aa(&self, scale: f64) -> bool {
        scale <= 1. || self.purpose == RenderPurpose::Final
    }

    pub(super) fn expose_group(
        &mut self,
        comp: &RenderComp,
        indices: &[usize],
        canvas: IRect,
        scale: f64,
        depth: usize,
        ops: &mut Vec<LayerOp>,
    ) -> Result<(), RenderError> {
        let camera = comp.view_camera();
        let lens = camera.depth_of_field
            && camera.projection == Projection::Perspective
            && camera.aperture > 0.
            && camera.blur_level > 0.
            && camera.focus_distance > 0.;
        let float_aa = self.mesh_aa(scale) && self.float_output;
        let has_model = indices.iter().any(|&i| {
            let l = &comp.layers[i];
            matches!(l.content, LayerContent::Model(_) | LayerContent::Mesh(_)) || l.extrusion > 0.
        });
        let shutter = comp.motion_blur.as_ref().filter(|_| {
            self.native_motion_blur
                && indices
                    .iter()
                    .any(|&i| !comp.layers[i].motion_samples.is_empty())
        });
        if !has_model || (!lens && !float_aa && shutter.is_none()) {
            return self.group_3d(comp, indices, canvas, scale, depth, ops);
        }
        let times = shutter.map_or(1, |m| m.times.len().max(1));
        // Stratify the lens over the shutter, without multiplying two large
        // sample counts. Give every shutter time exactly the same weight.
        let taps: usize = if lens {
            if self.purpose == RenderPurpose::Final {
                32
            } else {
                16
            }
        } else {
            1
        };
        let positions = if float_aa { 4 } else { 1 };
        let samples = taps.div_ceil(times * positions) * times * positions;
        let path = comp.layers[indices[0]].path.clone();
        let mut scene = comp.clone();
        scene.motion_blur = None;
        // Reuse the backdrop for blend modes which depend on lower groups.
        let mut background = Vec::new();
        if !ops.is_empty() {
            let base = self.exposure_image(comp, canvas, scale, std::mem::take(ops));
            background.push(LayerOp::canvas(path.clone(), base, canvas, scale));
        }
        let mut accumulated = None;
        for k in 0..samples {
            let time = (k / positions) % times;
            let mut view = if shutter.is_some() {
                comp.sample_camera(time)
            } else {
                camera
            };
            if let Some(m) = shutter.filter(|m| !m.lights.is_empty()) {
                scene.lights = m
                    .lights
                    .get(time)
                    .map_or_else(|| comp.lights.clone(), |l| l.to_vec());
            }
            for &i in indices {
                let layer = &comp.layers[i];
                let out = &mut scene.layers[i];
                out.motion_samples = Arc::default();
                out.content_samples = Arc::default();
                if shutter.is_some()
                    && let Some(n) = (time * layer.content_samples.len()).checked_div(times)
                    && let Some(content) = layer.content_samples.get(n)
                {
                    out.content = content.clone();
                }
                out.matrix_3d = layer.matrix_3d;
                out.transform = layer.transform;
                if shutter.is_some()
                    && let Some(at) = layer.motion_samples.get(time)
                {
                    out.matrix_3d = at.matrix_3d.or(layer.matrix_3d);
                    out.transform = at.transform;
                } else if view != camera {
                    // An unblurred layer keeps the frame's camera placement.
                    let zoom = camera.zoom / view.zoom.max(1e-6);
                    let place =
                        view.world * DMat4::from_scale(DVec3::new(zoom, zoom, 1.)) * camera.view();
                    out.matrix_3d = layer.matrix_3d.map(|m| place * m);
                }
            }
            if lens {
                sample_lens(&mut view, k, samples);
            }
            view.depth_of_field = false;
            if float_aa {
                // RGBA32F does not guarantee hardware MSAA resolve. Use a
                // rotated four-tap grid and keep all colours in float32.
                let (x, y) = [(-3., -1.), (1., -3.), (3., 1.), (-1., 3.)][k % 4];
                let shift = DVec2::new(x, y) * scale / 8.;
                match view.projection {
                    Projection::Perspective => {
                        view.world.z_axis += view.world.x_axis * (shift.x / view.zoom)
                            + view.world.y_axis * (shift.y / view.zoom);
                    }
                    Projection::Orthographic { scale } => {
                        view.world *= DMat4::from_translation((shift / scale).extend(0.))
                    }
                }
            }
            scene.camera = Some(view);
            let mut draws = background.clone();
            self.group_3d(&scene, indices, canvas, scale, depth, &mut draws)?;
            let over = self.exposure_image(&scene, canvas, scale, draws);
            // A running mean lets the texture pool recycle previous samples.
            accumulated = Some(match accumulated {
                None => over,
                Some(base) => self.push(Node {
                    key: hash_of(&("model exposure", base, over, k)),
                    kind: NodeKind::Mix(MixNode {
                        layer: path.clone(),
                        base,
                        over,
                        alpha: None,
                        coverage: MixCoverage::Weight(1. / (k + 1) as f32),
                    }),
                    rect: canvas,
                    pixel_scale: scale,
                    cacheable: false,
                }),
            });
        }
        ops.push(LayerOp::canvas(path, accumulated.unwrap(), canvas, scale));
        Ok(())
    }

    fn exposure_image(
        &mut self,
        comp: &RenderComp,
        canvas: IRect,
        scale: f64,
        ops: Vec<LayerOp>,
    ) -> NodeId {
        self.push(Node {
            key: hash_of(&("model sample", self.nodes.len())),
            kind: NodeKind::Composite(CompositeNode {
                prim: comp.path.clone(),
                time: comp.time,
                ops,
                clamp: self.clamp,
            }),
            rect: canvas,
            pixel_scale: scale,
            cacheable: false,
        })
    }
}

/// Off-axis thin lens. Translate the eye and shear its rays back towards
/// the focus plane so every point on that plane stays stationary.
fn sample_lens(camera: &mut Camera, k: usize, samples: usize) {
    let iris = camera.iris;
    let angle = k as f64 * 2.399963229728653;
    let (blades, round, rotation) = if iris.shape >= 3 {
        (
            f64::from(iris.shape),
            (iris.roundness / 100.).clamp(0., 1.),
            iris.rotation.to_radians(),
        )
    } else {
        (4., 0., 0.)
    };
    let sector = std::f64::consts::TAU / blades;
    let edge = (sector * 0.5).cos() / (((angle / sector + 0.5).fract() - 0.5) * sector).cos();
    let radius = ((k as f64 + 0.5) / samples as f64).sqrt() * (edge + (1. - edge) * round);
    let offset = DVec2::from_angle(rotation).rotate(DVec2::new(
        angle.cos() * iris.aspect_ratio.clamp(0.01, 100.),
        angle.sin(),
    )) * (radius * camera.aperture * camera.blur_level / 200.);
    let shift = camera.world.x_axis * offset.x + camera.world.y_axis * offset.y;
    camera.world.w_axis += shift;
    camera.world.z_axis -= shift / camera.focus_distance.max(1e-6);
}
