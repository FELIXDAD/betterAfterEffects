//! Inverse-mapped, single-layer distortions. Coordinates refer to pixel edges
//! in layer space. Most maps need the full input even for an output tile.
mod catalog;
mod reach;
pub(crate) mod warps;
mod wave_noise;

use crate::{
    Builtin, EffectTarget, TargetEffect, common, drawn, gpu, params::Params, rust_builtin,
};
use bae_gpu::wgpu;
use bae_model::{EffectDef, Time, Value};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};
pub(crate) use catalog::entries as builtins;
pub use catalog::options_zh;
use glam::{DMat3, DVec2, DVec3};
use gpu::{Binding, KernelKey, KernelSource, Resource, UniformWriter};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
enum Kind {
    Transform,
    TurbulentDisplace,
    WaveWarp,
    Bulge,
    Twirl,
    PolarCoordinates,
    CornerPin,
    Offset,
    Mirror,
    Spherize,
    Ripple,
    OpticsCompensation,
    PowerPin,
}

struct Distortion {
    kind: Kind,
    def: EffectDef,
}

// The same space is used for parameter defaults, the matrix and the shader.
fn layer(p: Params<'_>, input: IRect) -> (DVec2, DVec2) {
    let (r, s) = if p.p.layer_bounds.is_empty() {
        (input, 1.)
    } else {
        (p.p.layer_bounds, p.p.scale)
    };
    (
        DVec2::new(r.x0 as f64, r.y0 as f64) * s,
        DVec2::new(r.width() as f64, r.height() as f64) * s,
    )
}

fn point(p: Params<'_>, id: u32, origin: DVec2, size: DVec2) -> DVec2 {
    p.def
        .param(id)
        .and_then(|param| p.render_point(param, origin.to_array(), size.to_array()))
        .map_or(origin, DVec2::from_array)
}

fn square_to_quad([a, b, c, d]: [DVec2; 4]) -> DMat3 {
    let u = b - d;
    let v = c - d;
    let delta = a - b - c + d;
    let det = u.perp_dot(v);
    if det == 0. {
        return DMat3::ZERO;
    }
    let g = delta.perp_dot(v) / det;
    let h = u.perp_dot(delta) / det;
    DMat3::from_cols(
        (b - a + g * b).extend(g),
        (c - a + h * c).extend(h),
        a.extend(1.),
    )
}

fn project(m: DMat3, p: DVec2) -> DVec2 {
    let q = m * p.extend(1.);
    q.truncate() / q.z
}

/// Where CC Power Pin puts the corners of the picture: the pins, which Expansion
/// moves out in the pins' own perspective (AE 26.2.1).
fn power_pins(p: Params<'_>, origin: DVec2, size: DVec2) -> [DVec2; 4] {
    let pins = [2, 3, 4, 5].map(|id| point(p, id, origin, size));
    let low = DVec2::new(p.f(10), p.f(9)) * -0.01;
    let high = DVec2::new(p.f(11), p.f(12)) * 0.01 + 1.;
    let quad = square_to_quad(pins);
    if quad.determinant() == 0. {
        return pins;
    }
    [
        low,
        DVec2::new(high.x, low.y),
        DVec2::new(low.x, high.y),
        high,
    ]
    .map(|corner| project(quad, corner))
}

/// CC Power Pin's Perspective t (AE 26.2.1, 0 to 1): the perspective map of the
/// unit square with each axis remapped by e -> k e / (1 + (k - 1) e), k chosen
/// so the square's centre lands on (1 - t) x the pins' mean + t x the
/// perspective centre. Returns (ku, kv); 1 at t = 1.
fn power_pin_remap(pins: [DVec2; 4], t: f64) -> DVec2 {
    let h = square_to_quad(pins);
    if h.determinant() == 0. {
        return DVec2::ONE;
    }
    let mean = (pins[0] + pins[1] + pins[2] + pins[3]) * 0.25;
    let target = mean.lerp(project(h, DVec2::splat(0.5)), t.clamp(0., 1.));
    let e = project(h.inverse(), target);
    e / (DVec2::ONE - e)
}

/// Transform's motion blur, measured in AE 26.2.1: it blurs over its own Shutter
/// Angle whenever that is above zero, or over the comp's when Use Composition's
/// Shutter Angle is on and the layer is motion blurred (both switches). The
/// shutter opens at the frame, or at the comp's phase while the layer is
/// blurred, and always takes 16 samples at open + duration·k/16, k = 1…16,
/// whatever the comp's sample settings. Layer times.
fn shutter_times(v: Params<'_>) -> Vec<Time> {
    let p = v.p;
    let angle = match (v.b(9), p.motion_blur) {
        (false, _) => v.f(10),
        (true, true) => p.shutter_angle,
        (true, false) => 0.,
    };
    if angle <= 0. {
        return Vec::new();
    }
    let phase = if p.motion_blur { p.shutter_phase } else { 0. };
    let step = p.time_step.as_seconds() / p.layer_time_scale;
    (1..=BLUR_SAMPLES)
        .map(|k| {
            let offset = phase + angle * k as f64 / BLUR_SAMPLES as f64;
            p.time + Time::from_seconds(step * offset / 360.)
        })
        .collect()
}

const BLUR_SAMPLES: usize = 16;
/// Source pixels a side the shader averages itself (`AVERAGED` there); more
/// come from a coarse copy.
const AVERAGED: f64 = 16.;

impl Distortion {
    /// Transform's placements over the shutter, when they differ: the
    /// parameters at each sample time and their matrix. (Opacity is not
    /// blurred: AE 26.2.1 keeps the frame's.)
    fn blur<'a>(&self, p: Params<'a>, origin: DVec2, size: DVec2) -> Vec<(Params<'a>, DMat3)> {
        if self.kind != Kind::Transform || p.p.parameter_samples.is_empty() {
            return Vec::new();
        }
        let samples: Vec<_> = shutter_times(p)
            .into_iter()
            .map(|t| {
                let v = p.at_time(t);
                (v, self.matrix(v, origin, size))
            })
            .collect();
        let look = |v: &Params<'_>| [v.f(3), v.f(4), v.f(11)];
        let first = samples.first().map(|(v, m)| (look(v), *m));
        if samples.iter().all(|(v, m)| Some((look(v), *m)) == first) {
            return Vec::new();
        }
        samples
    }

    /// The most source pixels a side that Twirl and Transform average for one.
    fn widest_average(&self, p: Params<'_>, blur: &[(Params<'_>, DMat3)]) -> f64 {
        let shrunk = |p: Params<'_>| {
            let width = if p.b(11) { p.f(3) } else { p.f(4) };
            100. / p.f(3).abs().min(width.abs()).max(0.1)
        };
        match self.kind {
            Kind::Twirl => 1. + p.f(1).to_radians().abs(),
            Kind::Transform if blur.is_empty() => shrunk(p),
            Kind::Transform => blur.iter().map(|(p, _)| shrunk(*p)).fold(0., f64::max),
            _ => 0.,
        }
    }

    fn matrix(&self, p: Params<'_>, origin: DVec2, size: DVec2) -> DMat3 {
        let pt = |id| point(p, id, origin, size);
        if matches!(self.kind, Kind::CornerPin | Kind::PowerPin) {
            let power = self.kind == Kind::PowerPin;
            let quad = square_to_quad(if power {
                power_pins(p, origin, size)
            } else {
                [1, 2, 3, 4].map(pt)
            });
            let map = quad * DMat3::from_scale(size.recip()) * DMat3::from_translation(-origin);
            return if power && p.b(7) && map.determinant() != 0. {
                map.inverse()
            } else {
                map
            };
        }
        let axis = p.f(6).to_radians();
        let shear = DMat3::from_cols(
            DVec3::new(1., p.f(5).to_radians().tan(), 0.),
            DVec3::Y,
            DVec3::Z,
        );
        let scale = DVec2::new(if p.b(11) { p.f(3) } else { p.f(4) }, p.f(3)) / 100.;
        DMat3::from_translation(pt(2))
            * DMat3::from_angle(-axis)
            * shear
            * DMat3::from_angle(axis + p.f(7).to_radians())
            * DMat3::from_scale(scale)
            * DMat3::from_translation(-pt(1))
    }
}

impl Effect for Distortion {
    /// Wave Warp and Ripple travel at their wave speed.
    fn varies_with_time(&self, _params: &EffectParams<'_>) -> bool {
        matches!(self.kind, Kind::WaveWarp | Kind::Ripple)
    }

    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn filters_transformed_vectors(&self, _instance: &bae_render::RenderEffect) -> bool {
        self.kind == Kind::Transform
    }

    fn parameter_times(&self, p: &EffectParams<'_>) -> Vec<Time> {
        if self.kind != Kind::Transform {
            return Vec::new();
        }
        shutter_times(Params::new(&self.def, p))
    }

    fn parameter_ids(&self) -> &'static [u32] {
        // Transform's placement and opacity; the other kinds sample nothing.
        &[1, 2, 3, 4, 5, 6, 7, 8, 11]
    }

    fn ink_output(&self, params: &EffectParams<'_>, ink: IRect) -> Option<IRect> {
        match self.kind {
            Kind::Transform => Some(self.output_bounds(params, ink)),
            _ => self.reach(Params::new(&self.def, params), ink),
        }
    }

    fn output_bounds(&self, params: &EffectParams<'_>, input: IRect) -> IRect {
        if input.is_empty() {
            return input;
        }
        let p = Params::new(&self.def, params);
        let (origin, size) = layer(p, input);
        match self.kind {
            // Unstretch fills the layer.
            Kind::PowerPin if p.b(7) => input,
            Kind::CornerPin | Kind::PowerPin | Kind::Transform => {
                let mut lo = DVec2::splat(f64::INFINITY);
                let mut hi = -lo;
                let blur = self.blur(p, origin, size);
                let matrices = if blur.is_empty() {
                    vec![self.matrix(p, origin, size)]
                } else {
                    blur.into_iter().map(|(_, m)| m).collect()
                };
                for m in matrices {
                    if m.determinant() == 0. {
                        continue;
                    }
                    for x in [input.x0, input.x1] {
                        for y in [input.y0, input.y1] {
                            let q = m * DVec3::new(x as f64, y as f64, 1.);
                            let xy = q.truncate() / q.z;
                            lo = lo.min(xy);
                            hi = hi.max(xy);
                        }
                    }
                }
                if !lo.is_finite() {
                    return IRect::EMPTY;
                }
                let drawn = IRect::new(
                    lo.x.floor() as i32,
                    lo.y.floor() as i32,
                    hi.x.ceil() as i32,
                    hi.y.ceil() as i32,
                );
                // It fades out over a pixel and a half outside its edges.
                drawn.inflate(if self.kind == Kind::PowerPin { 2 } else { 0 })
            }
            Kind::TurbulentDisplace if p.b(13) => {
                let d = (p.f(2).abs() * p.p.scale).ceil() as i32;
                IRect::new(input.x0 - d, input.y0 - d, input.x1 + d, input.y1 + d)
            }
            // They push the picture past the layer's edges (AE 26.2.1), Bulge unless
            // those are pinned.
            Kind::Bulge if p.f(4) <= 0. || p.b(7) => input,
            Kind::Bulge | Kind::Spherize | Kind::Ripple => self.reach(p, input).unwrap_or(input),
            Kind::OpticsCompensation if p.b(2) && p.popup(6) > 1 && p.f(1) > 0. => {
                let phi = p.f(1).to_radians() * 0.5;
                let center = point(p, 4, origin, size);
                let reference = match p.popup(3) {
                    2 => size.y,
                    3 => size.length(),
                    _ => size.x,
                } * 0.5;
                let extent = (center - origin).abs().max((origin + size - center).abs());
                let tangent = phi.tan() * extent.length() / reference;
                let factor = 1. / (1. - tangent * tangent).max(f64::EPSILON).sqrt();
                let limit = match p.popup(6) {
                    2 => 2.,
                    3 => 4.,
                    _ => f64::INFINITY,
                };
                let spread = (size * (factor.clamp(1., limit) - 1.) * 0.5)
                    .min(DVec2::splat((1 << 26) as f64))
                    .ceil()
                    .as_ivec2();
                IRect::new(
                    input.x0.saturating_sub(spread.x),
                    input.y0.saturating_sub(spread.y),
                    input.x1.saturating_add(spread.x),
                    input.y1.saturating_add(spread.y),
                )
            }
            _ => input,
        }
    }
    fn input_roi(&self, params: &EffectParams<'_>, roi: IRect) -> IRect {
        // Wrapping and projective maps can reach the opposite side of the
        // previous effect. The render graph intersects this with its extent.
        const FULL: IRect = IRect::new(-1 << 26, -1 << 26, 1 << 26, 1 << 26);
        if roi.is_empty() {
            return roi;
        }
        if self.kind != Kind::Mirror || params.scale != 1. || params.layer_bounds.is_empty() {
            return FULL;
        }
        let p = Params::new(&self.def, params);
        let (origin, size) = layer(p, roi);
        let center = point(p, 1, origin, size) + 0.5;
        let angle = p.f(2);
        // Keep shader roundoff below the extra pixel allowed for it below.
        if !center.is_finite()
            || center.abs().max_element() > 65536.
            || !(-360.0..=360.0).contains(&angle)
            || !IRect::new(-65536, -65536, 65536, 65536).contains(&roi)
        {
            return FULL;
        }
        // The fold line is inside the ROI. On either side the map is affine,
        // so only reflected corners can extend its bounds. Keep the layer
        // itself intact to share its source with other readers of the comp.
        let mut input = roi.union(&params.layer_bounds);
        let n = DVec2::from_angle(angle.to_radians());
        for x in [roi.x0, roi.x1] {
            for y in [roi.y0, roi.y1] {
                let v = DVec2::new(x as f64, y as f64);
                let q = v - n * (2. * (v - center).dot(n).max(0.));
                let [x, y] = q.floor().as_ivec2().to_array();
                // Bilinear neighbors and f32 roundoff near the fold.
                input = input.union(&IRect::new(x - 2, y - 2, x + 2, y + 2));
            }
        }
        input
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

const NOISE_AT: usize = 368 + 64 * BLUR_SAMPLES;
const WAVE_AT: usize = NOISE_AT + 4 * 256;
const COARSE_AT: usize = WAVE_AT + 16;
const UNIFORM_SIZE: usize = COARSE_AT + 32;
// Indexed by Kind. Each entry compiles only the sampling functions it uses.
const COLORS: [&str; 13] = [
    "transform_color",
    "turbulent_color",
    "wave_color",
    "bulge_color",
    "twirl_color",
    "polar_color",
    "corner_color",
    "offset_color",
    "mirror_color",
    "spherize_color",
    "ripple_color",
    "optics_color",
    "corner_color",
];
fn pipeline(
    rt: &gpu::Runtime,
    format: wgpu::TextureFormat,
    color: &'static str,
) -> Result<Arc<gpu::Kernel>, RenderError> {
    let key = KernelKey {
        owner: "bae.effects/distort".into(),
        entry: color.into(),
        variant: gpu::format_key(format),
    };
    rt.kernel(&key, || {
        Ok(KernelSource {
            label: color,
            wgsl: [crate::common::STORED, bae_gpu::wgsl!("warp.wgsl")]
                .concat()
                .replace("WORKING_FORMAT", crate::blur::format_name(format)?)
                .replace("SAMPLE_COLOR", color),
            entry: "warp",
            bindings: vec![
                (0, Binding::Uniform(UNIFORM_SIZE as u32)),
                (1, Binding::Texture),
                (2, Binding::Storage(format)),
                (3, Binding::Texture),
            ],
            workgroup: [8, 8, 1],
        })
    })
}
pub(crate) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    for color in COLORS {
        pipeline(rt, format, color)?;
    }
    Ok(())
}

impl TargetEffect for Distortion {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        // Written for full resolution: run on the input's texels.
        crate::target::in_texel_space(target, params, input, roi, |target, input, roi| {
            self.encode_texels(target, params, input, roi)
        })
    }
}

impl Distortion {
    fn encode_texels(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let p = Params::new(&self.def, params);
        let (origin, size) = layer(p, input.rect);
        // A collapsed transform has zero coverage, including in standalone renders.
        let rt = gpu::runtime(target.gpu());
        let kernel = pipeline(&rt, target.format(), COLORS[self.kind as usize])?;
        let out = drawn::output(target, &kernel, roi, input.pixel_scale)?;
        let input = common::premultiplied(target, input)?;
        let mut w = UniformWriter::with_size(UNIFORM_SIZE);
        w.i32s(
            0,
            &[input.rect.x0, input.rect.y0, input.rect.x1, input.rect.y1],
        )
        .i32s(16, &[roi.x0, roi.y0, roi.x1, roi.y1]);
        for (i, f) in [origin.x, origin.y, size.x, size.y].into_iter().enumerate() {
            w.f32(32 + 4 * i, f as f32);
        }
        w.f32(52, params.scale as f32)
            .f32(56, params.time.as_seconds() as f32)
            .u32(60, params.store() as u32);
        if self.kind == Kind::Bulge {
            let rx = p.f(1) * params.scale;
            let ry = p.f(2) * params.scale;
            if rx > 0. && ry > 0. {
                // AE normalizes Y in X-radius units using double precision. At an
                // exact ellipse boundary, express that rounding error in f32 ulps.
                let aspect = (ry * rx.recip()).recip();
                w.f32(
                    48,
                    (aspect.mul_add(ry, -rx) / ry * (1u32 << 29) as f64) as f32,
                );
            }
        }
        w.f32(64, f32::from(self.kind == Kind::PowerPin));
        for param in &self.def.params {
            let at = 64 + 16 * param.id as usize;
            if matches!(param.default, Some(Value::Vec2(_))) {
                let v = point(p, param.id, origin, size);
                w.f32(at, v.x as f32).f32(at + 4, v.y as f32);
            } else {
                w.f32(at, p.f(param.id) as f32);
            }
        }
        if self.kind == Kind::WaveWarp {
            // 2048 steps to a cycle of twice the width, rounded for each axis;
            // a degree of Phase is one.
            let samples = p.popup(8).clamp(1, 3) + 1;
            let width = p.f(3).max(1.) * params.scale * samples as f64;
            let (sin, cos) = p.f(4).to_radians().sin_cos();
            let start = p.f(7) - (p.f(5) * params.time.as_seconds()).fract() * 2048.;
            let step = [1024. / width * sin, -1024. / width * cos, start]
                .map(|steps| (steps * 65536.).round() as i64 as i32);
            w.i32s(WAVE_AT, &[step[0], step[1], step[2], samples as i32]);
            let table = wave_noise::table(p.popup(1) == 9);
            for (i, v) in table.iter().enumerate() {
                w.f32(NOISE_AT + 4 * i, *v);
            }
        }
        if self.kind == Kind::PowerPin {
            let pins = power_pins(p, origin, size);
            for (id, pin) in (2..).zip(pins) {
                w.f32(64 + 16 * id, pin.x as f32)
                    .f32(64 + 16 * id + 4, pin.y as f32);
            }
            let k = power_pin_remap(pins, p.f(6));
            w.f32(64 + 16 * 6 + 4, k.x as f32)
                .f32(64 + 16 * 6 + 8, k.y as f32);
        }
        if matches!(
            self.kind,
            Kind::Transform | Kind::CornerPin | Kind::PowerPin
        ) {
            let m = self.matrix(p, origin, size);
            let inv = if m.determinant() == 0. {
                DMat3::ZERO
            } else {
                m.inverse()
            };
            for (j, col) in inv.to_cols_array_2d().into_iter().enumerate() {
                for (i, c) in col.into_iter().enumerate() {
                    w.f32(304 + 16 * j + 4 * i, c as f32);
                }
            }
        }
        let blur = self.blur(p, origin, size);
        let mut coarse = input.clone();
        let widest = self.widest_average(p, &blur);
        if widest > AVERAGED {
            let block = (widest / AVERAGED).log2().ceil().min(6.).exp2();
            coarse.pixel_scale = 1.;
            coarse = crate::blur::reduce_level(target, &coarse, [block as i32; 2], false)?;
            let r = coarse.rect;
            w.i32s(COARSE_AT, &[r.x0, r.y0, r.x1, r.y1])
                .f32(COARSE_AT + 16, block as f32);
        }
        w.u32(352, blur.len() as u32);
        for (k, (v, m)) in blur.into_iter().enumerate() {
            let at = 368 + 64 * k;
            let inv = if m.determinant() == 0. {
                DMat3::ZERO
            } else {
                m.inverse()
            };
            for (j, col) in inv.to_cols_array_2d().into_iter().enumerate() {
                for (i, c) in col.into_iter().enumerate() {
                    w.f32(at + 16 * j + 4 * i, c as f32);
                }
            }
            for (i, f) in [p.f(8), v.f(3), v.f(4), v.f(11)].into_iter().enumerate() {
                w.f32(at + 48 + 4 * i, f as f32);
            }
        }
        let offset = gpu::push_uniform(&rt, &w);
        let resources = [
            Resource::Uniform,
            Resource::View(&input.view),
            Resource::View(&out.view),
            Resource::View(&coarse.view),
        ];
        drawn::run(target, &kernel, &resources, offset, &out, roi.size());
        Ok(out)
    }
}
