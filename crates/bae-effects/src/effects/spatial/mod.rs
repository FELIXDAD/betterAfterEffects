//! Spatial filters which need reduced intermediate textures, a derived input,
//! or access to the full source extent when rendering a tile.
pub(crate) mod choker;
pub(crate) mod definitions;
mod pass;
mod rect_shadow;
mod spread;
pub(crate) mod stylize;

pub(crate) use pass::{dispatch, prewarm};

use crate::{
    EffectTarget, TargetEffect,
    blur::{self, Edge},
    common,
    ink::Area,
    params::Params,
};
use bae_model::{EffectDef, Value};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError, Store};
use glam::DVec2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Directional,
    Radial,
    Mosaic,
    Unsharp,
    Glow,
    Shadow,
    LinearWipe,
    VenetianBlinds,
    RadialWipe,
}

#[derive(Debug)]
struct Spatial {
    kind: Kind,
    def: EffectDef,
}

fn translated(r: IRect, d: [f64; 2]) -> IRect {
    IRect::new(
        r.x0 + d[0].floor() as i32,
        r.y0 + d[1].floor() as i32,
        r.x1 + d[0].ceil() as i32,
        r.y1 + d[1].ceil() as i32,
    )
}

/// Linear Wipe's, Venetian Blinds' and Radial Wipe's Feather, measured in AE
/// 26.2: three box passes of radius 0.37 × Feather over the hard matte, its
/// edges repeated at the layer's bounds.
/// Radial Wipe blurs less below Feather 4 (radius 0.10 at 1, 0.35 at 2).
fn wipe_radius(p: Params<'_>, feather: u32, radial: bool) -> f64 {
    let f = p.f(feather).clamp(0., 32000.);
    let r = match f {
        _ if !radial || f >= 4. => 0.37 * f,
        _ if f >= 2. => 0.35 + (f - 2.) * (1.48 - 0.35) / 2.,
        _ if f >= 1. => 0.10 + (f - 1.) * 0.25,
        _ => 0.10 * f,
    };
    r * p.p.scale
}

fn shadow_softness(p: Params<'_>) -> f64 {
    p.f(5).clamp(0., 30000.) * p.p.scale
}

/// Drop Shadow's Softness, measured in AE 26.2.1: three box passes of radius
/// 0.185 × Softness (fractional end taps), not a Gaussian.
fn shadow_radius(p: Params<'_>) -> f64 {
    0.185 * shadow_softness(p)
}

/// Unsharp Mask's blur (AE 26.2.1, read off lines at radii from 0.11 to 500):
/// three boxes over each other, below a box radius of one pixel a bell.
fn unsharp_plan(p: Params<'_>, input: IRect, edge: Edge, out: IRect) -> blur::Plan {
    let radius = p.f(2).clamp(0.1, 500.) * p.p.scale;
    let boxes = 0.7385 * radius;
    if boxes >= 1. {
        let sigma = blur::boxes_sigma(3, boxes);
        return blur::plan_averaged(blur::Shape::Boxes, input, [sigma; 2], edge, out);
    }
    let end = 1. + 2. * radius;
    let bell = |d: f64| ((-2.3781 * (d / end).powi(2)).exp() - 0.09255).max(0.);
    blur::plan_gaussian(input, [end / 3.; 2], edge, out).with_taps(bell)
}

/// Glow's blur of what it keeps of each pixel.
fn glow_plan(input: IRect, sigma: [f64; 2], out: IRect) -> blur::Plan {
    blur::plan_averaged(blur::Shape::Gaussian, input, sigma, Edge::Transparent, out)
}

/// The least difference Unsharp Mask sharpens. Colour Mode spreads the lower
/// 0.7 of the slider over 0.075, twice that above radius 5 and four times
/// above 10.
fn unsharp_threshold(p: Params<'_>) -> f64 {
    let threshold = p.f(3).clamp(0., 1.);
    if !p.b(4) {
        return threshold;
    }
    let steps = (p.f(2).max(0.1) / 5.).log2().ceil().clamp(0., 2.);
    let knee = 0.075 * steps.exp2();
    if threshold <= 0.7 {
        threshold / 0.7 * knee
    } else {
        knee + (threshold - 0.7) / 0.3 * (1. - knee)
    }
}

/// Where Drop Shadow's Direction and Distance lead. AE (26.2.1) rounds twice to
/// `f32`, which decides the pixel at 30 or 180 degrees.
fn fall(p: Params<'_>) -> [f64; 2] {
    let angle = f64::from((p.f(3) - 90.).to_radians() as f32);
    let distance = p.f(4).clamp(0., 4000.) * p.p.scale;
    [angle.cos(), angle.sin()].map(|v| f64::from((v * distance) as f32))
}

/// What Radial Blur reads a pixel from: places on both sides of it on the way around the
/// centre, or to and from it.
struct Around {
    /// In pixels, as AE keeps it.
    center: DVec2,
    spin: bool,
    /// From one end to the other: radians, or a share of the distance from the centre.
    way: f64,
}

impl Around {
    fn of(p: Params<'_>, layer: IRect) -> Self {
        let [w, h] = layer.size().map(f64::from);
        // (The default is a share of the layer, so only a point that is set counts.)
        let point = match p.p.value(2) {
            Some(Value::Vec2(v)) => v.map(|x| x * p.p.scale),
            _ => [f64::from(layer.x0) + 0.5 * w, f64::from(layer.y0) + 0.5 * h],
        };
        // AE 26.2.1 keeps the point in 1/65536 of the layer and turns around a whole
        // pixel, up to two before it.
        let center = [(point[0], layer.x0, w), (point[1], layer.y0, h)].map(|(at, x0, n)| {
            let share = ((at - f64::from(x0)) / n * 65536.).floor();
            f64::from(x0) + (share * (n - 2.).max(0.) / 65536.).floor() + 0.5
        });
        let amount = p.f(1).clamp(0., 1000.);
        let spin = p.popup(3) == 1;
        Self {
            center: center.into(),
            spin,
            way: if spin {
                amount.to_radians()
            } else {
                amount / 200.
            },
        }
    }

    /// The pixels `r` is made of.
    fn read(&self, r: IRect) -> IRect {
        let half = 0.5 * self.way;
        self.reach(r, [1. - half, 1. + half])
    }

    /// The pixels something of `r` gets to. `None`: any, some being read from beyond the
    /// centre.
    fn shown(&self, r: IRect) -> Option<IRect> {
        let half = 0.5 * self.way;
        if self.spin {
            return Some(self.reach(r, [1.; 2]));
        }
        (half < 1.).then(|| self.reach(r, [1. / (1. + half), 1. / (1. - half)]))
    }

    fn reach(&self, r: IRect, scaled: [f64; 2]) -> IRect {
        // (Read at sixteenths of a pixel, and between pixels.)
        let area = Area::of(r).grown(DVec2::splat(2.));
        let half = 0.5 * self.way;
        match self.spin {
            true => (area.swept(self.center, half)).union(area.swept(self.center, -half)),
            false => area.scaled(self.center, scaled),
        }
        .pixels()
    }
}

/// The whole pixels the shadow is moved by.
fn offset(p: Params<'_>) -> [f64; 2] {
    fall(p).map(f64::trunc)
}

fn color(p: Params<'_>, id: u32) -> [f32; 4] {
    match p.value(id) {
        Some(Value::Color(v)) => v.map(|c| c as f32),
        _ => [0.; 4],
    }
}

// Horizontal edge-alpha profiles measured at lengths 1, 2, 4, 8, 10, 15,
// 20 and 50 in AE 26: sigma 1.14, 1.38, 2.16, 3.53, 4.36, 6.26, 8.17, 19.58.
fn directional(p: Params<'_>) -> ([f64; 2], f64) {
    let length = p.f(2).clamp(0., 1000.);
    let sigma = if length < 1. {
        length * 1.14
    } else if length < 2. {
        1.14 + (length - 1.) * 0.24
    } else if length < 4. {
        1.38 + (length - 2.) * 0.39
    } else if length < 8. {
        2.16 + (length - 4.) * 0.343
    } else {
        3.53 + (length - 8.) * 0.383
    };
    let angle = p.f(1).to_radians();
    (
        [angle.sin(), -angle.cos()].map(|v| if v.abs() < 1e-8 { 0. } else { v }),
        sigma * p.p.scale,
    )
}

impl Spatial {
    fn sigma(&self, p: Params<'_>) -> [f64; 2] {
        let scale = p.p.scale;
        match self.kind {
            Kind::Directional => {
                let (axis, sigma) = directional(p);
                axis.map(|v| sigma * v.abs())
            }
            Kind::Glow => super::blur::dimensions(p.popup(14))
                .map(|d| d * 0.4 * p.f(3).clamp(0., 1000.) * scale),
            _ => [0.; 2],
        }
    }
}

impl Effect for Spatial {
    fn filters_transformed_vectors(&self, _instance: &bae_render::RenderEffect) -> bool {
        matches!(
            self.kind,
            Kind::Shadow | Kind::Directional | Kind::Glow | Kind::Unsharp
        )
    }

    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn keeps_opaque(&self, instance: &bae_render::RenderEffect) -> bool {
        match self.kind {
            Kind::Unsharp => true,
            Kind::Shadow => matches!(instance.param(6), None | Some(Value::Bool(false))),
            // Not with the operations that cut it, nor laid under the glow by
            // "None": 1 - a + a can be a little less than 1.
            Kind::Glow => match instance.param(6) {
                None => true,
                Some(Value::Int(operation)) => !matches!(operation, 1 | 20..=23),
                _ => false,
            },
            _ => false,
        }
    }

    /// On an input it need not resample, only the blur of these looks at the
    /// pixels ([`blur::Plan::encode`]), or they hand the input back.
    fn premultiplies_input(&self, params: &EffectParams<'_>, input: &GpuImage) -> bool {
        matches!(self.kind, Kind::Glow | Kind::Shadow | Kind::Unsharp)
            && crate::target::texel_aligned(params, input)
    }

    fn repeats_edges(&self, _instance: &bae_render::RenderEffect) -> bool {
        self.kind == Kind::Radial
    }

    /// What lies at an edge goes on beyond it for Radial Blur.
    fn ink_in_room(&self, params: &EffectParams<'_>, ink: IRect, all: IRect) -> Option<IRect> {
        if self.kind != Kind::Radial || params.layer_bounds.is_empty() {
            return None;
        }
        let p = Params::new(&self.def, params);
        if p.f(1) == 0. || ink.is_empty() {
            return Some(ink);
        }
        let far = |on: bool| i32::from(on) << 20;
        let goes_on = IRect::new(
            ink.x0 - far(ink.x0 <= all.x0),
            ink.y0 - far(ink.y0 <= all.y0),
            ink.x1 + far(ink.x1 >= all.x1),
            ink.y1 + far(ink.y1 >= all.y1),
        );
        let around = Around::of(p, super::image_grid::layer_rect(params));
        around.shown(goes_on).map(|shown| shown.intersect(&all))
    }

    fn output_bounds(&self, params: &EffectParams<'_>, input: IRect) -> IRect {
        if input.is_empty() {
            return input;
        }
        let p = Params::new(&self.def, params);
        if self.kind == Kind::Shadow {
            let shadow = translated(input, fall(p));
            let drawn = if p.b(6) { shadow } else { input.union(&shadow) };
            // AE draws nothing farther out, though its blur goes on.
            return drawn.inflate((0.5 * shadow_softness(p)).ceil() as i32);
        }
        let [x, y] = self.sigma(p).map(|s| {
            if self.kind == Kind::Directional {
                (s * 3.).ceil() as i32
            } else {
                blur::radius(s)
            }
        });
        let spread = IRect::new(input.x0 - x, input.y0 - y, input.x1 + x, input.y1 + y);
        match self.kind {
            Kind::Glow | Kind::Directional => spread,
            _ => input,
        }
    }
    fn input_roi(&self, params: &EffectParams<'_>, roi: IRect) -> IRect {
        if roi.is_empty() {
            return roi;
        }
        let p = Params::new(&self.def, params);
        match self.kind {
            Kind::Radial if params.input_all.is_some() && !params.layer_bounds.is_empty() => {
                let around = Around::of(p, super::image_grid::layer_rect(params));
                roi.union(&around.read(roi))
            }
            // Both filters depend on the previous effect's full extent (which
            // may have grown beyond the layer). The renderer clips this request
            // against that upstream extent before allocating a texture.
            Kind::Radial | Kind::Mosaic => IRect::new(-1 << 26, -1 << 26, 1 << 26, 1 << 26),
            Kind::Directional => {
                let (axis, sigma) = directional(p);
                if axis.contains(&0.) && sigma >= 6. {
                    blur::plan_gaussian(IRect::EMPTY, self.sigma(p), Edge::Transparent, roi).read
                } else {
                    let [x, y] = axis.map(|v| (v.abs() * (3. * sigma).ceil()).ceil() as i32);
                    IRect::new(roi.x0 - x, roi.y0 - y, roi.x1 + x, roi.y1 + y)
                }
            }
            // The matte is computed, not read: only the layer under the ROI.
            Kind::LinearWipe | Kind::VenetianBlinds | Kind::RadialWipe => roi,
            Kind::Shadow => {
                let sample = translated(roi, offset(p).map(|v| -v));
                let r = shadow_radius(p);
                let plan = blur::plan_box(IRect::EMPTY, [r; 2], 3, Edge::Transparent, sample);
                roi.union(&plan.read)
            }
            Kind::Unsharp => {
                let plan = unsharp_plan(p, IRect::EMPTY, Edge::Transparent, roi);
                roi.union(&plan.read).inflate(spread::REACH)
            }
            Kind::Glow => {
                let plan = glow_plan(IRect::EMPTY, self.sigma(p), roi);
                roi.union(&plan.read)
            }
        }
    }
    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        out: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(ctx, params, input, out)
    }
}

impl TargetEffect for Spatial {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        // Resampled, a picture can have a soft edge.
        let aligned = crate::target::texel_aligned(params, input);
        let params = EffectParams {
            input_opaque: params.input_opaque && aligned,
            ..*params
        };
        // Written for full resolution: run on the input's texels.
        crate::target::in_texel_space(target, &params, input, roi, |target, input, roi| {
            self.encode_texels(target, &params, input, roi)
        })
    }
}

impl Spatial {
    fn encode_texels(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let p = Params::new(&self.def, params);
        let all = params.input_all.filter(|_| self.kind == Kind::Radial);
        let bounds = all.unwrap_or_else(|| self.output_bounds(params, input.rect));
        let out = roi.intersect(&bounds);
        let identity = matches!(
            self.kind,
            Kind::Unsharp
                | Kind::Radial
                | Kind::LinearWipe
                | Kind::VenetianBlinds
                | Kind::RadialWipe
        ) && p.f(1) == 0.
            // AE only sharpens.
            || self.kind == Kind::Unsharp && p.f(1) < 0.;
        if out.is_empty() || identity {
            return Ok(input.clone());
        }
        let input = match self.kind {
            // Their blur reads the input as it comes.
            Kind::Glow | Kind::Shadow | Kind::Unsharp => input.clone(),
            _ => common::premultiplied(target, input)?,
        };
        let how = params.store();
        let sigma = self.sigma(p);
        match self.kind {
            Kind::Directional => {
                let (axis, sd) = directional(p);
                if axis.contains(&0.) && sd >= 6. {
                    return blur::plan_gaussian(input.rect, sigma, Edge::Transparent, out)
                        .stored(how)
                        .encode(target, &input);
                }
                dispatch(
                    target,
                    "directional",
                    &input,
                    &input,
                    out,
                    &[[axis[0] as f32, axis[1] as f32, sd as f32, 0.]],
                    how,
                )
            }
            Kind::Radial => {
                let layer = match params.layer_bounds.is_empty() {
                    true => input.rect,
                    false => super::image_grid::layer_rect(params),
                };
                let Around { center, spin, way } = Around::of(p, layer);
                let high = p.popup(4) == 2;
                let density = match (spin, high) {
                    (true, _) => 0.9,
                    (false, true) => 1.,
                    (false, false) => 0.5,
                };
                dispatch(
                    target,
                    "radial",
                    &input,
                    &input,
                    out,
                    &[
                        [
                            center.x as f32,
                            center.y as f32,
                            way as f32,
                            f32::from(u8::from(spin)),
                        ],
                        [
                            (density * way) as f32,
                            if high { 255. } else { 16. },
                            p.f(6) as f32,
                            0.,
                        ],
                    ],
                    how,
                )
            }
            Kind::Mosaic => {
                let [w, h] = input.rect.size();
                let n = [(p.f(1) as u32).clamp(1, w), (p.f(2) as u32).clamp(1, h)];
                let grid = [[n[0] as f32, n[1] as f32, p.b(3) as u8 as f32, 0.]];
                if p.b(3) {
                    return dispatch(target, "mosaic_output", &input, &input, out, &grid, how);
                }
                let rows = dispatch(
                    target,
                    "mosaic_rows",
                    &input,
                    &input,
                    IRect::from_size(n[0], h),
                    &grid,
                    Store::All,
                )?;
                let cells = dispatch(
                    target,
                    "mosaic_cells",
                    &rows,
                    &rows,
                    IRect::from_size(n[0], n[1]),
                    &grid,
                    Store::All,
                )?;
                dispatch(target, "mosaic_output", &input, &cells, out, &grid, how)
            }
            Kind::Unsharp => {
                let givers = spread::encode(target, params, &input)?;
                unsharp_plan(p, input.rect, Edge::Repeat, out)
                    .stored(how)
                    .encode_given(
                        target,
                        &input,
                        givers.as_ref(),
                        &pass::UNSHARP,
                        &[
                            [p.f(1) as f32 / 100., unsharp_threshold(p) as f32, 0., 0.],
                            [0.; 4],
                            [f32::from(u8::from(params.float)), 0., 0., 0.],
                        ],
                    )
            }
            Kind::LinearWipe | Kind::VenetianBlinds | Kind::RadialWipe => {
                let blinds = self.kind == Kind::VenetianBlinds;
                let radial = self.kind == Kind::RadialWipe;
                let kind = usize::from(blinds) + 2 * usize::from(radial);
                let layer = if params.layer_bounds.is_empty() {
                    input.rect
                } else {
                    let s = params.scale;
                    let b = params.layer_bounds;
                    IRect::new(
                        (f64::from(b.x0) * s).floor() as i32,
                        (f64::from(b.y0) * s).floor() as i32,
                        (f64::from(b.x1) * s).ceil() as i32,
                        (f64::from(b.y1) * s).ceil() as i32,
                    )
                };
                let width = if blinds {
                    p.f(3).max(1.) * p.p.scale
                } else {
                    0.
                };
                let r = wipe_radius(p, [3, 4, 5][kind], radial);
                let center = match self.def.param(3) {
                    Some(def) if radial => p
                        .render_point(
                            def,
                            [f64::from(layer.x0), f64::from(layer.y0)],
                            [f64::from(layer.width()), f64::from(layer.height())],
                        )
                        .unwrap_or_default()
                        .map(|v| v as f32),
                    _ => [0.; 2],
                };
                let args = |hard: bool| {
                    [
                        [
                            kind as f32,
                            (p.f(1).clamp(0., 100.) * 0.01) as f32,
                            p.f(2).to_radians() as f32,
                            width as f32,
                        ],
                        [layer.x0, layer.y0, layer.x1, layer.y1].map(|v| v as f32),
                        [f32::from(u8::from(hard)), 0., 0., 0.],
                        [
                            center[0],
                            center[1],
                            p.f(2).to_radians() as f32,
                            p.popup(4) as f32,
                        ],
                    ]
                };
                if r <= 0. {
                    return dispatch(target, "wipe_apply", &input, &input, out, &args(true), how);
                }
                let plan = blur::plan_box(layer, [r; 2], 3, Edge::Repeat, out);
                let matte_rect = plan.read.intersect(&layer);
                let matte = dispatch(
                    target,
                    "wipe_matte",
                    &input,
                    &input,
                    matte_rect,
                    &args(false),
                    Store::All,
                )?;
                let soft = plan.encode(target, &matte)?;
                dispatch(target, "wipe_apply", &input, &soft, out, &args(false), how)
            }
            Kind::Shadow => {
                // Whole pixels: the shadow's texels lie on the layer's.
                let d = offset(p);
                // (Not on Windows before it is measured there.)
                if params.input_opaque && crate::gpu::runtime(target.gpu()).metal {
                    let [r, g, b, _] = color(p, 1);
                    let shadow = rect_shadow::Shadow {
                        radius: shadow_radius(p),
                        offset: d,
                        color: [r, g, b, p.f(2) as f32 / 255.],
                        only: p.b(6),
                    };
                    return rect_shadow::encode(target, &input, &shadow, out, how);
                }
                let region = translated(out, d.map(|x| -x));
                let mut image = blur::plan_box(
                    input.rect,
                    [shadow_radius(p); 2],
                    3,
                    Edge::Transparent,
                    region,
                )
                .stored(how)
                .encode_between(
                    target,
                    &input,
                    &pass::SHADOW,
                    &[
                        [
                            d[0] as f32,
                            d[1] as f32,
                            p.f(2) as f32 / 255.,
                            p.b(6) as u8 as f32,
                        ],
                        color(p, 1),
                    ],
                )?;
                image.rect = out;
                Ok(image)
            }
            Kind::Glow => self.glow(target, p, &input, out),
        }
    }

    fn glow(
        &self,
        target: &mut dyn EffectTarget,
        p: Params<'_>,
        input: &GpuImage,
        out: IRect,
    ) -> Result<GpuImage, RenderError> {
        let settings = [
            [
                p.popup(1) as f32,
                p.f(2) as f32 / 255.,
                p.f(4) as f32,
                p.popup(5) as f32,
            ],
            [
                p.popup(6) as f32,
                p.popup(7) as f32,
                p.popup(8) as f32,
                p.f(9) as f32,
            ],
            [
                p.f(10) as f32 / 360.,
                p.f(11) as f32,
                f32::from(u8::from(p.p.float)),
                0.,
            ],
            color(p, 12),
            color(p, 13),
        ];
        let plan = glow_plan(input.rect, self.sigma(p), out);
        if plan.read.intersect(&input.rect).is_empty() {
            return Ok(input.clone());
        }
        plan.stored(p.p.store())
            .encode_between(target, input, &pass::GLOW, &settings)
    }
}

fn blurred(
    target: &mut dyn EffectTarget,
    input: &GpuImage,
    sigma: [f64; 2],
    edge: Edge,
    out: IRect,
) -> Result<GpuImage, RenderError> {
    if sigma.map(blur::radius) == [0, 0] {
        return Ok(input.clone());
    }
    blur::plan_gaussian(input.rect, sigma, edge, out).encode(target, input)
}

/// Simplified Chinese popup labels in AE menu order (disk values start at one).
pub fn options_zh(match_name: &str, param_id: u32) -> Option<&'static [&'static str]> {
    Some(match (match_name, param_id) {
        ("ADBE Box Blur2", 3) => &["水平和垂直", "水平", "垂直"],
        ("ADBE Radial Blur", 3) => &["旋转", "缩放"],
        ("ADBE Radial Blur", 4) => &["低", "高"],
        ("ADBE Glo2", 1) => &["Alpha 通道", "颜色通道"],
        ("ADBE Glo2", 5) => &["顶端", "后面", "无"],
        ("ADBE Glo2", 6) => &[
            "无",
            "正常",
            "相加",
            "相乘",
            "溶解",
            "滤色",
            "叠加",
            "柔光",
            "强光",
            "变暗",
            "变亮",
            "差值",
            "色相",
            "饱和度",
            "颜色",
            "发光度",
            "颜色减淡",
            "颜色加深",
            "排除",
            "模板 Alpha",
            "模板亮度",
            "轮廓 Alpha",
            "轮廓亮度",
            "冷光预乘",
            "Alpha 添加",
        ],
        ("ADBE Glo2", 7) => &["原始颜色", "A 和 B 颜色", "任意映射"],
        ("ADBE Glo2", 8) => &["锯齿 A>B", "锯齿 B>A", "三角形 A>B>A", "三角形 B>A>B"],
        ("ADBE Glo2", 14) => &["水平和垂直", "水平", "垂直"],
        ("ADBE Radial Wipe", 4) => &["顺时针", "逆时针", "两者兼有"],
        _ => return stylize::options_zh(match_name, param_id),
    })
}
