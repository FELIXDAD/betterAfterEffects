use super::PixelCode;
use super::curve_settings::{CHANNELS, CurveSettings};
use crate::catalog::DefBuilder;
use crate::gpu::UniformWriter;
use crate::target::{EffectTarget, TargetEffect};
use bae_model::{EffectDef, ParamKind, Value};
use bae_plugin::declarative::{PixelFunction, render_chain};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};

pub(super) static CODE: PixelCode = PixelCode {
    source: bae_gpu::wgsl!("curves.wgsl"),
    uniform: "Curves",
    function: "curves",
    bytes: 16 + 5 * 2048,
};

#[derive(Debug)]
pub(crate) struct Curves {
    pub def: EffectDef,
    in_chain: PixelFunction,
}

impl Curves {
    pub fn new() -> (Self, Vec<(u32, String)>) {
        let mut b = DefBuilder::new("ADBE CurvesCustom", "Curves", "Color Correction").popup(
            2,
            "Channel:",
            "通道:",
            1,
            &["RGB", "Red", "Green", "Blue", "Alpha"],
        );
        b.push(
            1,
            "Curves",
            "曲线",
            ParamKind::CurvePoints,
            Some(Value::FloatList(vec![])),
        );
        let (def, zh) = b.build();
        let curves = Self {
            def,
            in_chain: CODE.in_chain(uniform),
        };
        (curves, zh)
    }
}

// Natural cubic through ordered knots. The tridiagonal system has zero
// second derivatives at both endpoints. Outside the knots the curve is flat.
pub(super) fn samples(points: &mut Vec<[f64; 2]>) -> [f64; 1024] {
    points.sort_by(|a, b| a[0].total_cmp(&b[0]));
    points.dedup_by(|a, b| a[0] == b[0]);
    let n = points.len();
    let mut second = vec![0.; n];
    let mut rhs = vec![0.; n];
    for i in 1..n - 1 {
        let [x, y] = points[i];
        let [x0, y0] = points[i - 1];
        let [x1, y1] = points[i + 1];
        let t = (x - x0) / (x1 - x0);
        let den = t * second[i - 1] + 2.;
        second[i] = (t - 1.) / den;
        rhs[i] =
            (6. * ((y1 - y) / (x1 - x) - (y - y0) / (x - x0)) / (x1 - x0) - t * rhs[i - 1]) / den;
    }
    for i in (0..n - 1).rev() {
        second[i] = second[i] * second[i + 1] + rhs[i];
    }
    let mut i = 0;
    std::array::from_fn(|k| {
        let x = k as f64 / 1023.;
        while i + 1 < n && x >= points[i + 1][0] {
            i += 1;
        }
        let [x0, y0] = points[i];
        if i + 1 == n || x <= x0 {
            return y0;
        }
        let [x1, y1] = points[i + 1];
        let dx = x1 - x0;
        let b = (x - x0) / dx;
        let a = 1. - b;
        a * y0
            + b * y1
            + ((a * a * a - a) * second[i] + (b * b * b - b) * second[i + 1]) * dx * dx / 6.
    })
}

impl Effect for Curves {
    fn def(&self) -> &EffectDef {
        &self.def
    }
    fn per_pixel(&self, _p: &EffectParams<'_>) -> Option<&dyn std::any::Any> {
        Some(&self.in_chain)
    }
    fn render_chain(
        &self,
        ctx: &mut EncodeContext<'_>,
        chain: &[(&dyn std::any::Any, EffectParams<'_>)],
        input: &GpuImage,
        roi: IRect,
    ) -> Result<Option<GpuImage>, RenderError> {
        render_chain(ctx, chain, input, roi)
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

impl TargetEffect for Curves {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        // Written for full resolution: run on the input's texels.
        crate::target::in_texel_space(target, p, input, roi, |target, input, roi| {
            let roi = roi.intersect(&input.rect);
            match uniform(p) {
                Some(u) if !roi.is_empty() => CODE.draw(target, u, input, roi),
                _ => Ok(input.clone()),
            }
        })
    }
}

/// What the shader needs but the origin. `None`: nothing changes.
fn uniform(p: &EffectParams<'_>) -> Option<UniformWriter> {
    let settings = CurveSettings::from_value(p.value(1));
    let changed: Vec<usize> = (0..CHANNELS)
        .filter(|&ch| !settings.is_identity(ch))
        .collect();
    if changed.is_empty() {
        return None;
    }
    // Two 16-bit samples per word keep all five 1024-entry curves inside
    // the portable 16 KiB uniform limit. No image pixels leave the GPU.
    let mut u = UniformWriter::with_size(CODE.bytes);
    u.u32(8, u32::from(p.float));
    let mut active = 0;
    for ch in changed {
        active |= 1 << ch;
        for (i, pair) in settings.samples(ch).as_chunks::<2>().0.iter().enumerate() {
            let pack = |x: f64| (x.clamp(0., 1.) * 65535.).round() as u32;
            u.u32(16 + ch * 2048 + i * 4, pack(pair[0]) | pack(pair[1]) << 16);
        }
    }
    u.u32(12, active);
    Some(u)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spline_interpolates_knots_and_preserves_endpoints() {
        let y = samples(&mut vec![[1., 1.], [1. / 3., 0.75], [0., 0.]]);
        assert_eq!([y[0], y[341], y[1023]], [0., 0.75, 1.]);
        assert!(y[170] > 0.375);
    }
}
