//! Wipes that read a second layer or a composition camera.
mod definitions;
use crate::effects::{cc_map, comp_view, image_grid, layer_input};
use crate::{
    EffectTarget, TargetEffect,
    gpu::{self, Resource, UniformWriter},
    params::Params,
};
use bae_gpu::wgpu;
use bae_model::{EffectDef, Value};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError, effect::LayerDependency,
};
use glam::{DMat3, DVec2, DVec3, EulerRot};

pub(crate) use definitions::{card_wipe, cc_image_wipe};
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    CardWipe,
    CcImageWipe,
}
struct LayerWipe {
    def: EffectDef,
    mode: Mode,
}
const HEADER: usize = 256;
const BYTES: u32 = HEADER as u32 + 16 * 108;
const LABEL: &str = "bae.effects.layer-wipe";

fn kernel(
    rt: &gpu::Runtime,
    format: wgpu::TextureFormat,
) -> Result<std::sync::Arc<gpu::Kernel>, RenderError> {
    image_grid::kernel_with_inputs(
        rt,
        format,
        LABEL,
        bae_gpu::wgsl!("layer_wipe.wgsl"),
        BYTES,
        3,
    )
}
pub(crate) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    kernel(rt, format)?;
    cc_map::prewarm(rt)
}

impl LayerWipe {
    fn layers(&self, p: &EffectParams<'_>) -> [Option<LayerDependency>; 2] {
        match self.mode {
            Mode::CardWipe => [
                layer_input::dependency(p, 6, true),
                (Params::new(&self.def, p).popup(20) == 9)
                    .then(|| layer_input::dependency(p, 22, true))
                    .flatten(),
            ],
            Mode::CcImageWipe => [None, layer_input::dependency(p, 5, true)],
        }
    }
}
impl Effect for LayerWipe {
    /// It reads the time itself.
    fn varies_with_time(&self, _params: &bae_render::EffectParams<'_>) -> bool {
        true
    }

    fn def(&self) -> &EffectDef {
        &self.def
    }
    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        image_grid::layer_rect(p).union(&roi)
    }
    fn uses_scene(&self, p: &EffectParams<'_>) -> bool {
        let v = Params::new(&self.def, p);
        self.mode == Mode::CardWipe && (v.popup(28) == 3 || v.popup(64) == 3)
    }
    fn layer_dependencies(&self, p: &EffectParams<'_>) -> Vec<LayerDependency> {
        let mut deps: Vec<_> = self.layers(p).into_iter().flatten().collect();
        deps.dedup();
        deps
    }
    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(ctx, p, input, roi)
    }
}

fn point(v: Params<'_>, id: u32, rect: IRect) -> DVec2 {
    if let Some(xy) = v.p.point(id) {
        return DVec2::from_array(xy) * v.p.scale;
    }
    let Some(Value::Vec2(xy)) = v.value(id) else {
        return DVec2::ZERO;
    };
    DVec2::new(
        xy[0] * f64::from(rect.width()) / 640.,
        xy[1] * f64::from(rect.height()) / 360.,
    ) + DVec2::new(rect.x0.into(), rect.y0.into())
}

// Map the unit square to four screen-space corners. The third coordinate is
// retained through inversion so texture coordinates stay projectively correct.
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

/// From the screen to the unit square of the cards' plane, and where the camera is, in
/// pixels of that plane: in front of it is negative.
fn camera(v: Params<'_>, rect: IRect) -> (DMat3, DVec3) {
    let size = DVec2::new(rect.width().into(), rect.height().into()).max(DVec2::ONE);
    let middle = (size * 0.5).extend(0.);
    let widths = |widths: f64| middle - DVec3::Z * size.x * widths;
    let (matrix, camera) = match v.popup(28) {
        2 => {
            let auto = v.f(52) > 0.5;
            let away = widths(if auto { 1. } else { v.f(54) / 35. });
            (corners([44, 46, 48, 50].map(|id| point(v, id, rect))), away)
        }
        3 => {
            // The comp's, for which the layer lies in the comp's middle. A 2D layer in a
            // comp without one shows nothing (AE 26.2.1).
            let Some([right, down, away, zoom]) = comp_view::rows(v.p) else {
                return (DMat3::ZERO, middle);
            };
            let axes = [right, down, away].map(|[x, y, z, _]| DVec3::new(x.into(), y.into(), z.into()));
            let at = DVec3::from_array([right, down, away].map(|row| f64::from(row[3]))) * v.p.scale;
            let focal = f64::from(zoom[0]) * v.p.scale;
            let seen = |p: DVec3| {
                let p = DVec3::from_array(axes.map(|axis| axis.dot(p)));
                (p.truncate() * focal + middle.truncate() * p.z).extend(p.z)
            };
            let columns = [DVec3::X * size.x, DVec3::Y * size.y, -middle - at];
            (DMat3::from_cols_array_2d(&columns.map(|p| seen(p).to_array())), middle + at)
        }
        _ => {
            // As AE 26.2.1: the rotation named first in the menu comes first, and Z
            // turns the other way. The camera moves, Z Position widths of the layer
            // away; in the second half of the menu it is also what turns.
            let order = v.popup(42) - 1;
            let (axes, angles) = match order % 6 {
                1 => (EulerRot::YZX, [32, 34, 30]),
                2 => (EulerRot::ZXY, [34, 30, 32]),
                3 => (EulerRot::XZY, [30, 34, 32]),
                4 => (EulerRot::YXZ, [32, 30, 34]),
                5 => (EulerRot::XYZ, [30, 32, 34]),
                _ => (EulerRot::ZYX, [34, 32, 30]),
            };
            let turn = |id| if id == 34 { -v.f(id) } else { v.f(id) };
            let [a, b, c] = angles.map(|id| turn(id).to_radians());
            let rot = DMat3::from_euler(axes, a, b, c);
            let focal = size.x * v.f(40) / 35.;
            let pan = point(v, 36, rect) - middle.truncate();
            let away = (-pan).extend(size.x * v.f(38));
            let (origin, camera) = if order < 6 {
                (rot * -middle + away, middle - rot.transpose() * away)
            } else {
                (rot * (away - middle), middle - away)
            };
            let seen = |p: DVec3| (p.truncate() * focal + middle.truncate() * p.z).extend(p.z);
            let columns = [rot.x_axis * size.x, rot.y_axis * size.y, origin];
            (
                DMat3::from_cols_array_2d(&columns.map(|p| seen(p).to_array())),
                camera,
            )
        }
    };
    if matrix.determinant().abs() < 1e-10 {
        (DMat3::ZERO, camera)
    } else {
        (matrix.inverse(), camera)
    }
}
impl TargetEffect for LayerWipe {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let grid = image_grid::grid_scale(p, input);
        let rect = cc_map::layer_rect(p, input);
        let deps = self.layers(p);
        let resolve =
            |d: &Option<LayerDependency>| d.as_ref().and_then(|d| target.effect_layer(d)).cloned();
        let [back, mut map] = deps.each_ref().map(resolve);
        if self.mode == Mode::CcImageWipe {
            let v = Params::new(&self.def, p);
            let own = p.value(5).is_none().then_some(input);
            let property = cc_map::Property {
                index: v.popup(6) as u32,
                surface: false,
                whole: false,
            };
            let gradient = map.as_ref().or(own);
            map = gradient
                .map(|image| cc_map::cc_map(target, p, input, image, property, v.f(4)))
                .transpose()?;
        }
        let mut u = UniformWriter::with_size(BYTES as usize);
        for (i, img) in [
            input,
            back.as_ref().unwrap_or(input),
            map.as_ref().unwrap_or(input),
        ]
        .into_iter()
        .enumerate()
        {
            image_grid::image_coords(&mut u, i * 32, img, grid);
        }
        let v = Params::new(&self.def, p);
        u.i32s(96, &image_grid::rect4(roi))
            .i32s(112, &image_grid::rect4(rect))
            .f32s(
                128,
                &[
                    p.scale as f32,
                    p.time.as_seconds() as f32,
                    p.store() as u32 as f32,
                    f32::from(self.mode == Mode::CardWipe),
                ],
            );
        if self.mode == Mode::CardWipe {
            let (projection, camera) = camera(v, rect);
            u.f32s(240, &camera.as_vec3().to_array());
            for (i, col) in [projection.x_axis, projection.y_axis, projection.z_axis]
                .into_iter()
                .enumerate()
            {
                u.f32s(144 + i * 16, &col.as_vec3().to_array());
            }
            if let Some((pos, rgb)) = p.scene.and_then(|scene| scene.light) {
                u.f32s(192, &pos.map(|x| (x * p.scale) as f32))
                    .f32(204, 1.)
                    .f32s(208, &rgb);
            }
        }
        for param in &self.def.params {
            let id = param.id;
            if id >= 108 {
                continue;
            }
            let at = HEADER + id as usize * 16;
            match v.value(id) {
                Some(Value::Vec2(_)) => {
                    u.f32s(at, &point(v, id, rect).as_vec2().to_array());
                }
                Some(Value::Color(c)) => {
                    u.f32s(at, &c.map(|x| x as f32));
                }
                _ => {
                    u.f32(at, v.f(id) as f32);
                }
            }
        }
        u.u32(224, u32::from(back.is_some() || p.value(6).is_none()))
            .u32(
                228,
                u32::from(
                    map.is_some()
                        || p.value(if self.mode == Mode::CardWipe { 22 } else { 5 })
                            .is_none(),
                ),
            );
        let rt = gpu::runtime(target.gpu());
        let pipeline = kernel(&rt, target.format())?;
        let out = target.allocate(image_grid::pixel_rect(roi, grid), grid)?;
        let group = rt.bind_group(
            &pipeline,
            &[
                Resource::Uniform,
                Resource::View(&input.view),
                Resource::View(&back.as_ref().unwrap_or(input).view),
                Resource::View(&map.as_ref().unwrap_or(input).view),
                Resource::View(&out.view),
            ],
        );
        let mut pass = target
            .encoder()
            .begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some(LABEL),
                timestamp_writes: None,
            });
        gpu::dispatch(
            &mut pass,
            &pipeline,
            &group,
            &[gpu::push_uniform(&rt, &u)],
            roi.size(),
        );
        Ok(out)
    }
}
