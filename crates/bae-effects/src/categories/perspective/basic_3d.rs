use crate::{
    EffectTarget, Registry, TargetEffect,
    catalog::DefBuilder,
    effects::{image_grid, sampled::Shader},
    gpu,
    params::Params,
    rust_builtin,
};
use bae_gpu::wgpu;
use bae_model::{EffectDef, ParamKind, Value};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError, RenderPurpose,
};
use std::sync::Arc;

static SHADER: Shader = Shader {
    label: "bae.effects.basic_3d",
    source: &[
        bae_gpu::wgsl!("../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("basic_3d.wgsl"),
    ],
};

pub(super) fn register(r: &mut Registry) {
    let mut b = DefBuilder::new("ADBE Basic 3D", "Basic 3D", "Obsolete");
    for (id, en, zh) in [(1, "Swivel", "旋转"), (2, "Tilt", "倾斜")] {
        b.push(id, en, zh, ParamKind::Angle, Some(Value::Float(0.)));
    }
    let (def, names) = b
        .slider(
            3,
            "Distance to Image",
            "与图像的距离",
            0.,
            [-30000., 30000.],
            [-100., 100.],
            1,
            "percent",
        )
        .checkbox(4, "Specular Highlight", "镜面高光", false)
        .checkbox(5, "Preview", "预览", false)
        .build();
    r.native(
        prewarm,
        [rust_builtin(
            (Arc::new(Plane(def)), names),
            "basic-3d",
            "基本 3D",
            &["swivel", "tilt", "透视"],
        )],
    );
}
fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    SHADER.kernel(rt, format)?;
    Ok(())
}
/// Whether the layer is anywhere but where it was.
fn turned(v: &Params<'_>) -> bool {
    [1, 2, 3].iter().any(|id| v.f(*id) != 0.)
}
/// Sine and cosine of an angle in degrees.
fn angle(degrees: f64) -> [f64; 2] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [sin, cos]
}
struct Plane(EffectDef);
impl Effect for Plane {
    fn def(&self) -> &EffectDef {
        &self.0
    }
    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        let layer = image_grid::layer_rect(p);
        if layer.is_empty() { roi } else { layer }
    }
    /// The turned layer, also where it is past its own edges (AE 26.2.1).
    fn output_bounds(&self, p: &EffectParams<'_>, input: IRect) -> IRect {
        let v = Params::new(&self.0, p);
        let layer = image_grid::layer_rect(p);
        if input.is_empty() || layer.is_empty() || !turned(&v) {
            return input;
        }
        let layer = layer.to_rect();
        let [width, height] = [layer.x1 - layer.x0, layer.y1 - layer.y0];
        let ([sa, ca], [sb, cb]) = (angle(v.f(1)), angle(v.f(2)));
        let far = width * (1.0 + v.f(3) * 0.01);
        let corners = [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)].map(|(x, y)| {
            let [x, y] = [x * width, y * height];
            [x * ca + y * sa * sb, y * cb, far - x * sa + y * ca * sb]
        });
        if corners.iter().all(|c| c[2] <= 0.0) {
            return IRect::EMPTY;
        }
        // One of them beside or behind the eye: it goes on without an end.
        let end = f64::from(1 << 26);
        if corners.iter().any(|c| c[2] < width * 1e-3) {
            return IRect::new(-(1 << 26), -(1 << 26), 1 << 26, 1 << 26);
        }
        let on_screen = |axis: usize, middle: f64| {
            let of = corners.map(|c| middle + c[axis] / c[2] * width);
            let low = of.iter().copied().fold(end, f64::min).max(-end);
            let high = of.iter().copied().fold(-end, f64::max).min(end);
            // (Its edge is a pixel wide.)
            [low.floor() as i32 - 1, high.ceil() as i32 + 1]
        };
        let [x0, x1] = on_screen(0, (layer.x0 + layer.x1) * 0.5);
        let [y0, y1] = on_screen(1, (layer.y0 + layer.y1) * 0.5);
        IRect::new(x0, y0, x1, y1)
    }
    fn render(
        &self,
        t: &mut EncodeContext<'_>,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(t, p, input, roi)
    }
}
impl TargetEffect for Plane {
    fn encode(
        &self,
        t: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let v = Params::new(&self.0, p);
        let wire = v.b(5) && p.purpose == RenderPurpose::Preview;
        if roi.is_empty() || (!wire && !v.b(4) && !turned(&v)) {
            return Ok(input.clone());
        }
        SHADER.dispatch_last(t, v, roi, input, [], [u32::from(wire), 0])
    }
}
