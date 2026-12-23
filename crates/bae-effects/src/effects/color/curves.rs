use super::curve_settings::{CHANNELS, CurveSettings};
use super::{PixelCode, STORED};
use crate::catalog::DefBuilder;
use crate::gpu::UniformWriter;
use crate::target::{EffectTarget, TargetEffect};
use bae_model::{EffectDef, ParamKind, Value};
use bae_plugin::declarative::{PixelFunction, render_chain};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderEffect, RenderError};

pub(super) static CODE: PixelCode = PixelCode {
    source: &[STORED, bae_gpu::wgsl!("curves.wgsl")],
    uniform: "Curves",
    function: "curves",
    bytes: SAMPLES + 5 * 2048,
};
/// Where the curves' samples start.
const SAMPLES: usize = 16 + 5 * 16;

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

/// A curve over the input range and how fast it goes on below 0 and above 1.
pub(super) struct Sampled {
    pub values: [f64; 1024],
    pub ends: [f64; 2],
}

/// The curve through `points` in 8 and 16 bpc: flat outside them.
pub(super) fn samples(points: &mut Vec<[f64; 2]>) -> [f64; 1024] {
    spline(points, false).values
}

// Natural cubic through ordered knots. The tridiagonal system has zero
// second derivatives at both endpoints. Outside the knots the curve is flat;
// `open` (32 bpc, AE 26.2.1) it goes straight on below a first knot at input 0
// and above a last one at input or output 1.
pub(super) fn spline(points: &mut Vec<[f64; 2]>, open: bool) -> Sampled {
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
    let slope = |i: usize| {
        let ([x0, y0], [x1, y1]) = (points[i], points[i + 1]);
        ((y1 - y0) / (x1 - x0), (x1 - x0) / 6.)
    };
    let ([first, _], [last, end]) = (points[0], points[n - 1]);
    let mut ends = [0.; 2];
    if open && n > 1 && first <= 0. {
        let (straight, sixth) = slope(0);
        ends[0] = straight - sixth * (2. * second[0] + second[1]);
    }
    if open && n > 1 && (last >= 1. || end >= 1.) {
        let (straight, sixth) = slope(n - 2);
        ends[1] = straight + sixth * (second[n - 2] + 2. * second[n - 1]);
    }
    let mut i = 0;
    let values = std::array::from_fn(|k| {
        let x = k as f64 / 1023.;
        while i + 1 < n && x >= points[i + 1][0] {
            i += 1;
        }
        let [x0, y0] = points[i];
        if i + 1 == n {
            return y0 + ends[1] * (x - x0);
        }
        if x <= x0 {
            return y0;
        }
        let [x1, y1] = points[i + 1];
        let dx = x1 - x0;
        let b = (x - x0) / dx;
        let a = 1. - b;
        a * y0
            + b * y1
            + ((a * a * a - a) * second[i] + (b * b * b - b) * second[i + 1]) * dx * dx / 6.
    });
    Sampled { values, ends }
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
    fn keeps_opaque(&self, instance: &RenderEffect) -> bool {
        CurveSettings::from_value(instance.param(1)).is_identity(4)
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
    u.u32(8, p.store() as u32);
    let mut active = 0;
    for ch in changed {
        active |= 1 << ch;
        let curve = settings.sampled(ch, p.float);
        // In 32 bpc a curve can go past black and white between its points.
        let (least, most) = if p.float {
            let of = |f: fn(f64, f64) -> f64| curve.values.into_iter().fold(curve.values[0], f);
            (of(f64::min), of(f64::max))
        } else {
            (0., 1.)
        };
        let span = most - least;
        let [below, above] = curve.ends;
        u.f32s(16 + ch * 16, &[least, span, below, above].map(|v| v as f32));
        for (i, pair) in curve.values.as_chunks::<2>().0.iter().enumerate() {
            let pack = |x: f64| {
                let part = (x - least) / span.max(1e-12);
                (part.clamp(0., 1.) * 65535.).round() as u32
            };
            u.u32(
                SAMPLES + ch * 2048 + i * 4,
                pack(pair[0]) | pack(pair[1]) << 16,
            );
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

    /// Read off After Effects 26.2.1 in 32 bpc, a ramp from -0.4 to 2.
    #[test]
    fn in_32_bpc_a_curve_goes_on_past_its_ends() {
        let level = |p: &[[u8; 2]]| p.iter().map(|p| p.map(|v| f64::from(v) / 255.)).collect();
        for (points, ends) in [
            (&[[0, 0], [90, 120], [255, 240]][..], [1.441, 0.531]),
            (&[[0, 0], [128, 240], [255, 255]], [2.316, -0.319]),
            (&[[0, 0], [100, 200], [180, 255]], [2.365, 0.396]),
            (&[[0, 0], [200, 254]], [1.27, 0.]),
            (&[[30, 0], [200, 255]], [0., 1.5]),
            (&[[60, 80], [130, 60], [190, 200]], [0., 0.]),
        ] {
            let mut points: Vec<[f64; 2]> = level(points);
            let got = spline(&mut points, true);
            let off = |i: usize| (got.ends[i] - ends[i]).abs();
            assert!(
                off(0) < 0.002 && off(1) < 0.002,
                "{points:?}: {:?}",
                got.ends
            );
            assert_eq!(spline(&mut points, false).ends, [0.; 2]);
        }
        let over = spline(&mut level(&[[0, 0], [128, 240], [255, 255]]), true);
        let most = over.values.into_iter().fold(0., f64::max);
        assert!((most - 1.05).abs() < 0.01, "{most}");
    }
}
