use super::temporal_stats::{Levels, Smoothing};
use crate::blur::{self, Edge};
use crate::catalog::DefBuilder;
use crate::gpu::UniformWriter;
use crate::params::Params;
use crate::target::{EffectTarget, TargetEffect};
use bae_model::{EffectDef, ParamKind};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderEffect, RenderError,
    effect::LayerDependency,
};

pub(super) const UNIFORM_BYTES: usize = 112;

/// The brightness around a pixel is looked up in a picture this many times
/// smaller.
const STRIDE: f64 = 4.;

/// The powers of `share` in shadow.wgsl for a Tonal Width in percent (AE
/// 26.2.1, within two levels of its table).
fn shape(width: f64) -> [f32; 2] {
    const WIDTHS: [f64; 13] = [
        0., 10., 20., 25., 30., 40., 50., 60., 70., 75., 80., 90., 100.,
    ];
    const INNER: [f64; 13] = [
        18.43, 12.68, 8.73, 7.24, 6.02, 4.16, 2.88, 2.04, 1.49, 1.31, 1.17, 1.03, 1.,
    ];
    const OUTER: [f64; 13] = [
        2.11, 1.73, 1.48, 1.38, 1.31, 1.2, 1.12, 1.07, 1.03, 1.02, 1.01, 1., 1.,
    ];
    let inner = interpolate(&WIDTHS, &INNER.map(f64::ln), width).exp();
    [inner as f32, interpolate(&WIDTHS, &OUTER, width) as f32]
}

/// How often a Shadow or Highlight Amount in percent doubles the power that a
/// channel's distance to white (to black) is raised to: at 50, twice (the
/// fourth power), at 100, three times (AE 26.2.1).
fn doublings(amount: f64) -> f32 {
    const AT: [f64; 13] = [0., 1., 2., 5., 10., 15., 20., 25., 30., 40., 50., 75., 100.];
    const TIMES: [f64; 13] = [
        0., 0.1918, 0.294, 0.5176, 0.7962, 1.0215, 1.1936, 1.3499, 1.4948, 1.7595, 2., 2.5322, 3.,
    ];
    interpolate(&AT, &TIMES, amount) as f32
}

/// How much the colour follows the change in brightness for a Color Correction
/// from -100 to 100 (AE 26.2.1; from 0 up it starts steeply).
fn colour(correction: f64) -> f32 {
    const AT: [f64; 23] = [
        -100., -90., -75., -50., -40., -30., -20., -10., -5., -2., 0., 2., 5., 10., 15., 20., 30.,
        40., 50., 60., 75., 90., 100.,
    ];
    const GAIN: [f64; 23] = [
        -0.763, -0.726, -0.658, -0.509, -0.433, -0.346, -0.246, -0.132, -0.068, -0.028, 0., 0.221,
        0.37, 0.56, 0.724, 0.875, 1.158, 1.429, 1.7, 1.961, 2.363, 2.772, 3.07,
    ];
    interpolate(&AT, &GAIN, correction) as f32
}

fn interpolate(at: &[f64], values: &[f64], x: f64) -> f64 {
    let i = at
        .iter()
        .rposition(|a| *a <= x)
        .unwrap_or(0)
        .min(at.len() - 2);
    let t = ((x - at[i]) / (at[i + 1] - at[i])).clamp(0., 1.);
    values[i] + (values[i + 1] - values[i]) * t
}

#[derive(Debug)]
pub(crate) struct ShadowHighlight(EffectDef);

impl ShadowHighlight {
    pub fn new() -> (Self, Vec<(u32, String)>) {
        let mut b = DefBuilder::new(
            "ADBE ShadowHighlight",
            "Shadow/Highlight",
            "Color Correction",
        )
        .checkbox(1, "Auto Amounts", "自动数量", true);
        let slider = |b: DefBuilder, id, name, zh, default, min, max, unit| {
            b.slider(id, name, zh, default, [min, max], [min, max], 2, unit)
        };
        b = slider(b, 2, "Shadow Amount", "阴影数量", 50., 0., 100., "percent");
        b = slider(
            b,
            3,
            "Highlight Amount",
            "高光数量",
            0.,
            0.,
            100.,
            "percent",
        );
        b = slider(
            b,
            4,
            "Temporal Smoothing (seconds)",
            "瞬时平滑（秒）",
            0.,
            0.,
            10.,
            "seconds",
        );
        b = b.checkbox(5, "Scene Detect", "场景检测", false);
        b.push(6, "More Options", "更多选项", ParamKind::GroupStart, None);
        for (id, name, zh, default, min, max, unit) in [
            (
                7,
                "Shadow Tonal Width",
                "阴影色调宽度",
                50.,
                0.,
                100.,
                "percent",
            ),
            (8, "Shadow Radius", "阴影半径", 30., 0., 100., "pixels"),
            (
                9,
                "Highlight Tonal Width",
                "高光色调宽度",
                50.,
                0.,
                100.,
                "percent",
            ),
            (10, "Highlight Radius", "高光半径", 30., 0., 100., "pixels"),
            (11, "Color Correction", "颜色校正", 20., -100., 100., "none"),
            (
                12,
                "Midtone Contrast",
                "中间调对比度",
                0.,
                -100.,
                100.,
                "none",
            ),
            (13, "Black Clip", "修剪黑色", 0.01, 0., 50., "percent"),
            (14, "White Clip", "修剪白色", 0.01, 0., 50., "percent"),
        ] {
            b = slider(b, id, name, zh, default, min, max, unit);
        }
        b.push(15, "More Options", "更多选项", ParamKind::GroupEnd, None);
        let (def, zh) = slider(
            b,
            16,
            "Blend With Original",
            "与原始图像混合",
            0.,
            0.,
            100.,
            "percent",
        )
        .build();
        (Self(def), zh)
    }
}

impl Effect for ShadowHighlight {
    /// It reads the time itself.
    fn varies_with_time(&self, _params: &bae_render::EffectParams<'_>) -> bool {
        true
    }

    fn def(&self) -> &EffectDef {
        &self.0
    }
    fn keeps_opaque(&self, _: &RenderEffect) -> bool {
        true
    }
    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        let v = Params::new(&self.0, p);
        if roi.is_empty() || v.f(16) >= 100. {
            return roi;
        }
        // The histogram and the small picture are of the whole upstream image,
        // including any growth by earlier effects. Graph clips to its bounds.
        IRect::new(i32::MIN / 2, i32::MIN / 2, i32::MAX / 2, i32::MAX / 2)
    }
    fn layer_dependencies(&self, p: &EffectParams<'_>) -> Vec<LayerDependency> {
        let v = Params::new(&self.0, p);
        if !v.b(1) || v.f(16) >= 100. {
            return Vec::new();
        }
        Smoothing::new(p, v.f(4)).dependencies()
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

impl TargetEffect for ShadowHighlight {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        // Written for full resolution: run on the input's texels.
        crate::target::in_texel_space(target, p, input, roi, |target, input, roi| {
            self.encode_texels(target, p, input, roi)
        })
    }
}

impl ShadowHighlight {
    fn encode_texels(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let v = Params::new(&self.0, p);
        let roi = roi.intersect(&input.rect);
        if roi.is_empty() || v.f(16) >= 100. {
            return Ok(input.clone());
        }
        let input = crate::common::premultiplied(target, input)?;
        let out = super::output(target, "shadow_highlight", roi, input.pixel_scale)?;
        let size = input.texel_size();
        let stride = (STRIDE * p.scale).round().max(1.);
        let small = size.map(|n| n.div_ceil(stride as u32));
        let mut u = UniformWriter::with_size(UNIFORM_BYTES);
        u.i32s(0, &[roi.x0 - input.rect.x0, roi.y0 - input.rect.y0]);
        u.u32(8, size[0]).u32(12, size[1]);
        u.u32(16, small[0]).u32(20, small[1]).u32(24, stride as u32);
        u.u32(28, u32::from(v.b(1)));
        let share = |id| (v.f(id) / 100.) as f32;
        u.f32s(32, &[2, 3].map(|id| doublings(v.f(id))));
        u.f32s(40, &[8, 10].map(|id| f32::from(v.f(id) > 0.)));
        u.f32s(48, &shape(v.f(7))).f32s(56, &shape(v.f(9)));
        let power = 3.5f64.powf(v.f(12) / 100.) as f32;
        u.f32s(64, &[colour(v.f(11)), power]);
        u.f32s(72, &[13, 14, 16].map(share));

        let mut terms = None;
        let mut around = |target: &mut dyn EffectTarget, id| -> Result<GpuImage, RenderError> {
            let sigma = v.f(id) * p.scale / stride;
            if sigma <= 0. {
                return Ok(input.clone());
            }
            let rect = IRect::from_size(small[0], small[1]);
            let terms = match &terms {
                Some(terms) => terms,
                None => {
                    let out = target.allocate(rect, 1.)?;
                    super::dispatch(target, "around_terms", &u, &[&input], &out, small)?;
                    terms.insert(out)
                }
            };
            let blurred = if blur::radius(sigma) == 0 {
                terms.clone()
            } else {
                blur::plan_gaussian(rect, [sigma; 2], Edge::Repeat, rect).encode(target, terms)?
            };
            let out = target.allocate(rect, 1.)?;
            super::dispatch(target, "around_sum", &u, &[&input, &blurred], &out, small)?;
            Ok(out)
        };
        let shadows = around(target, 8)?;
        let highlights = if v.f(8) == v.f(10) {
            shadows.clone()
        } else {
            around(target, 10)?
        };
        let counted = v.b(1) || v.f(13) > 0. || v.f(14) > 0.;
        let smooths = v.b(1) && v.f(4) > 0.;
        u.u32(88, u32::from(counted) + u32::from(smooths));
        u.u32(92, u32::from(v.f(8) == v.f(10)));
        u.u32(96, p.store() as u32);
        let stats = if smooths {
            let own = statistics(target, &u, &input, 258)?;
            let levels = |of: &GpuImage| Levels {
                map: of.clone(),
                width: 1,
                histogram: of.clone(),
                histogram_at: 2,
                apart: 0.5,
            };
            let smoothing = Smoothing::new(p, v.f(4));
            let amounts = smoothing.follow(target, levels(&own), |target, frame| {
                let frame = crate::common::premultiplied(target, frame)?;
                Ok(levels(&statistics(target, &u, &frame, 258)?))
            })?;
            let stats = target.allocate(IRect::from_size(1, 1), 1.)?;
            super::dispatch(target, "smoothed", &u, &[&own, &amounts], &stats, [8, 8])?;
            stats
        } else if counted {
            statistics(target, &u, &input, 1)?
        } else {
            input.clone()
        };
        super::dispatch(
            target,
            "shadow_highlight",
            &u,
            &[&input, &shadows, &highlights, &stats],
            &out,
            roi.size(),
        )?;
        Ok(out)
    }
}

/// The levels the clips cut at and the automatic amounts, in `texels` texels
/// (`percentiles`).
fn statistics(
    target: &mut dyn EffectTarget,
    u: &UniformWriter,
    input: &GpuImage,
    texels: u32,
) -> Result<GpuImage, RenderError> {
    // Four histograms side by side (`shadow.wgsl`).
    let bins = target.allocate(IRect::from_size(256, 256), 1.)?;
    let stats = target.allocate(IRect::from_size(texels, 1), 1.)?;
    let [width, height] = input.texel_size();
    let mut u = u.clone();
    u.u32(8, width).u32(12, height);
    // Some 500,000 pixels tell the clips and the amounts as well as all do.
    let step = (f64::from(width) * f64::from(height) / 400_000.).sqrt();
    u.u32(84, step.max(1.) as u32);
    super::dispatch(target, "histogram", &u, &[input], &bins, [128, 128])?;
    super::dispatch(target, "percentiles", &u, &[&bins], &stats, [8, 8])?;
    Ok(stats)
}
