//! Stylize and perspective filters with spatial sampling or intermediate images.
mod definitions;

use super::{color, dispatch};
use crate::{
    EffectTarget, TargetEffect,
    blur::{self, Edge},
    common,
    params::Params,
};
use bae_model::EffectDef;
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError, Store};

pub(in crate::effects::spatial) use definitions::options_zh;

pub(crate) use definitions::{radial_shadow_builtin, stylize_builtins};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Emboss,
    ColorEmboss,
    Cartoon,
    Roughen,
    Tile,
    RadialShadow,
}

#[derive(Debug)]
struct Stylize {
    kind: Kind,
    def: EffectDef,
}

fn rect_point(rect: IRect, fraction: f64) -> [f64; 2] {
    [
        f64::from(rect.x0) + f64::from(rect.width()) * fraction,
        f64::from(rect.y0) + f64::from(rect.height()) * fraction,
    ]
}

fn scaled(rect: IRect, pivot: [f64; 2], factors: [f64; 2]) -> IRect {
    if rect.is_empty() || factors.contains(&0.) {
        return IRect::EMPTY;
    }
    let [x, y] = pivot;
    let [sx, sy] = factors;
    IRect::new(
        ((f64::from(rect.x0) - x) * sx + x).floor() as i32,
        ((f64::from(rect.y0) - y) * sy + y).floor() as i32,
        ((f64::from(rect.x1) - x) * sx + x).ceil() as i32,
        ((f64::from(rect.y1) - y) * sy + y).ceil() as i32,
    )
}

fn layer(params: &EffectParams<'_>, fallback: IRect) -> IRect {
    if params.layer_bounds.is_empty() {
        fallback
    } else {
        scaled(params.layer_bounds, [0.; 2], [params.scale; 2])
    }
}

fn pos(p: Params<'_>, id: u32, fallback: [f64; 2]) -> [f64; 2] {
    p.p.point(id).map_or(fallback, |v| v.map(|x| x * p.p.scale))
}

fn relief(p: Params<'_>) -> [f32; 2] {
    let angle = p.f(1).to_radians();
    let distance = p.f(2).clamp(0., 1000.) * p.p.scale;
    [angle.sin(), -angle.cos()].map(|v| (v * distance) as f32)
}

/// Where AE ends a Gaussian: at a tenth of its middle, this many sigmas out.
fn cartoon_end() -> f64 {
    (2. * 10_f64.ln()).sqrt()
}

/// What Cartoon reads around a pixel, in pixels.
struct CartoonReach {
    /// Of one line of the smoothing (Detail Radius); 0: none.
    detail: i32,
    /// Of the strokes' blurs, and at least of the shades' slope.
    edge: i32,
    /// How far Edge Enhancement moves the picture at most.
    shift: f64,
}

impl CartoonReach {
    fn new(p: Params<'_>) -> Self {
        let scale = p.p.scale;
        let detail = p.f(2).clamp(0., 40.) * scale;
        let wide = p.f(10).clamp(0.001, 20.) * p.f(9).max(1.) * scale;
        Self {
            detail: if detail < 0.4 {
                0
            } else {
                detail.ceil() as i32
            },
            edge: if p.popup(1) == 1 {
                1
            } else {
                ((wide * cartoon_end()).ceil() as i32).max(1)
            },
            // Of light up to 8, brighter than white in float projects.
            shift: 8. * cartoon_gain(p).abs(),
        }
    }

    /// The picture that is moved, for `out`.
    fn moved(&self, out: IRect) -> IRect {
        if self.shift == 0. {
            return out;
        }
        out.inflate(self.shift.ceil() as i32 + 1)
    }

    /// The picture whose slopes move it, for a `moved` one: they are read 4 pixels
    /// out, along sides that go on for 4 more.
    fn shaded(&self, moved: IRect) -> IRect {
        moved.inflate(if self.shift == 0. { 0 } else { 9 })
    }

    /// The picture as it is after two rounds of smoothing: the strokes come of it, and
    /// the shades of one round more.
    fn smoothed(&self, moved: IRect) -> IRect {
        self.shaded(moved).inflate(self.edge.max(1 + self.detail))
    }
}

/// How many pixels Edge Enhancement moves the picture for each unit of light
/// between two sides of the square its slope is measured on.
fn cartoon_gain(p: Params<'_>) -> f64 {
    p.f(15).clamp(-100., 100.) * p.p.scale * 0.25 / 7.
}

fn rough_border(p: Params<'_>) -> f64 {
    p.f(2).clamp(0., 500.) * p.p.scale
}

fn rough_sigma(p: Params<'_>) -> [f64; 2] {
    [blur::border_sigma(p.f(2).clamp(0., 500.)) * p.p.scale; 2]
}

fn shadow_zoom(p: Params<'_>) -> f64 {
    1. / (1. - p.f(4).clamp(0., 100.) * 0.01).max(0.01)
}

fn shadow_sigma(p: Params<'_>) -> f64 {
    // Match the Gaussian spread measured at softness 1, 4, 10 and 30 in AE.
    let softness = p.f(5).clamp(0., 100.);
    let sigma = if softness <= 1. {
        0.76 * softness
    } else {
        0.50 + 0.265 * softness
    };
    sigma * p.p.scale
}

impl Effect for Stylize {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn output_bounds(&self, params: &EffectParams<'_>, input: IRect) -> IRect {
        let p = Params::new(&self.def, params);
        match self.kind {
            Kind::Tile => {
                let layer = layer(params, input);
                let scales = [p.f(4), p.f(5)].map(|v| v.clamp(0., 30000.) * 0.01);
                scaled(layer, rect_point(layer, 0.5), scales)
            }
            // As far as the picture moves, where that shows.
            Kind::Cartoon => input
                .inflate((CartoonReach::new(p).shift / 8. - 0.05).ceil().max(0.) as i32)
                .intersect(&layer(params, input)),
            // Beside what there is (1, 2), or as far as the blur (4).
            Kind::Roughen if matches!(p.popup(1), 1 | 2 | 4) && rough_border(p) > 0. => input
                .inflate(if p.popup(1) == 4 {
                    rough_border(p).ceil() as i32
                } else {
                    1
                })
                .intersect(&layer(params, input)),
            Kind::RadialShadow if p.b(9) => {
                let light = pos(p, 3, rect_point(layer(params, input), 0.25));
                let shadow = scaled(input, light, [shadow_zoom(p); 2])
                    .inflate(blur::radius(shadow_sigma(p)) + 1);
                if p.b(8) { shadow } else { input.union(&shadow) }
            }
            _ => input,
        }
    }

    fn input_roi(&self, params: &EffectParams<'_>, roi: IRect) -> IRect {
        let p = Params::new(&self.def, params);
        match self.kind {
            Kind::Tile | Kind::RadialShadow => IRect::new(-1 << 26, -1 << 26, 1 << 26, 1 << 26),
            Kind::Emboss | Kind::ColorEmboss => {
                let [x, y] = relief(p).map(|v| v.abs().ceil() as i32);
                IRect::new(roi.x0 - x, roi.y0 - y, roi.x1 + x, roi.y1 + y)
            }
            Kind::Cartoon => {
                let reach = CartoonReach::new(p);
                reach.smoothed(reach.moved(roi)).inflate(2 * reach.detail)
            }
            Kind::Roughen => blur::plan_shape(
                blur::Shape::Boxes,
                IRect::EMPTY,
                rough_sigma(p),
                Edge::Transparent,
                roi,
            )
            .read
            .union(&roi),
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

impl TargetEffect for Stylize {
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

impl Stylize {
    fn encode_texels(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let p = Params::new(&self.def, params);
        let out = roi.intersect(&self.output_bounds(params, input.rect));
        if out.is_empty() {
            return Ok(input.clone());
        }
        let input = common::premultiplied(target, input)?;
        match self.kind {
            Kind::Emboss | Kind::ColorEmboss => {
                let [x, y] = relief(p);
                dispatch(
                    target,
                    "emboss",
                    &input,
                    &input,
                    out,
                    &[
                        [x, y, p.f(3) as f32 * 0.01, p.f(4) as f32 * 0.01],
                        [
                            if self.kind == Kind::ColorEmboss {
                                1.
                            } else {
                                0.
                            },
                            0.,
                            0.,
                            0.,
                        ],
                    ],
                    params.store(),
                )
            }
            Kind::Cartoon => cartoon(target, &input, out, p),
            Kind::Roughen => roughen(target, &input, out, p),
            Kind::Tile => motion_tile(target, &input, out, p),
            Kind::RadialShadow => radial_shadow(target, &input, out, p),
        }
    }
}

fn motion_tile(
    target: &mut dyn EffectTarget,
    input: &GpuImage,
    out: IRect,
    p: Params<'_>,
) -> Result<GpuImage, RenderError> {
    let layer = layer(p.p, input.rect);
    let [x, y] = pos(p, 1, rect_point(layer, 0.5)).map(|v| v as f32);
    let [w, h] = layer.size();
    let span = |length: u32, id: u32| f64::from(length) * p.f(id).clamp(0., 100.) / 100.;
    let [tile_x, tile_y] = [span(w, 2), span(h, 3)];
    let [width, height] = [tile_x, tile_y].map(|span| (span.floor() as u32).max(1));
    let [cx, cy] = rect_point(layer, 0.5).map(|v| v as f32);
    let [hw, hh] = [w as f32 * p.f(4) as f32, h as f32 * p.f(5) as f32].map(|v| v * 0.005);

    // AE area-averages into an integer-sized tile, then places that tile with
    // subpixel interpolation at the original fractional tile size.
    let mut shape = layer;
    let mut sampled = input.clone();
    if width < w {
        shape = IRect::new(0, layer.y0, width as i32, layer.y1);
        sampled = dispatch(
            target,
            "tile_resize",
            &sampled,
            &sampled,
            shape,
            &[[layer.x0 as f32, w as f32, width as f32, 1.]],
            Store::All,
        )?;
    }
    if height < h {
        shape = IRect::new(shape.x0, 0, shape.x1, height as i32);
        sampled = dispatch(
            target,
            "tile_resize",
            &sampled,
            &sampled,
            shape,
            &[[layer.y0 as f32, h as f32, height as f32, 0.]],
            Store::All,
        )?;
    }
    dispatch(
        target,
        "motion_tile",
        &sampled,
        &sampled,
        out,
        &[
            [x, y, tile_x as f32, tile_y as f32],
            [
                shape.x0 as f32,
                shape.y0 as f32,
                width as f32,
                height as f32,
            ],
            [
                (p.f(7) / 360.).rem_euclid(1.) as f32,
                flag(p.b(6)),
                flag(p.b(8)),
                0.,
            ],
            [cx - hw, cy - hh, cx + hw, cy + hh],
        ],
        p.p.store(),
    )
}

fn flag(value: bool) -> f32 {
    f32::from(u8::from(value))
}

fn cartoon(
    target: &mut dyn EffectTarget,
    input: &GpuImage,
    out: IRect,
    p: Params<'_>,
) -> Result<GpuImage, RenderError> {
    let reach = CartoonReach::new(p);
    let scale = p.p.scale;
    let mode = p.popup(1);
    // Past the layer there is nothing to see, and black.
    let layer = layer(p.p, input.rect).union(&input.rect);
    let moved = reach.moved(out).intersect(&layer);
    let slopes = reach.shaded(moved).intersect(&layer);
    let smoothed = reach.smoothed(moved).intersect(&layer);

    let mut picture = dispatch(
        target,
        "cartoon_code",
        input,
        input,
        smoothed.inflate(2 * reach.detail).intersect(&layer),
        &[],
        Store::All,
    )?;
    let sigma = p.f(2).clamp(0., 40.) * scale / cartoon_end();
    // The weights' table has an entry each 0.092 of the squared difference.
    let threshold = p.f(3).max(0.001) * 0.001;
    let entries = 1. / (0.092 * threshold * threshold);
    let round = |target: &mut dyn EffectTarget, picture: GpuImage, rect: IRect| {
        if reach.detail == 0 {
            return Ok(picture);
        }
        // The lines above and below are for the columns that follow.
        let mut rows = rect;
        rows.y0 -= reach.detail;
        rows.y1 += reach.detail;
        let mut picture = picture;
        for (axis, rect) in [([1., 0.], rows), ([0., 1.], rect)] {
            let falls = (0.5 / (sigma * sigma)) as f32;
            picture = dispatch(
                target,
                "cartoon_smooth",
                &picture,
                &picture,
                rect.intersect(&layer),
                &[
                    [axis[0], axis[1], reach.detail as f32, falls],
                    [entries as f32, 0., 0., 0.],
                ],
                Store::All,
            )?;
        }
        Ok::<_, RenderError>(picture)
    };
    picture = round(target, picture, smoothed.inflate(reach.detail))?;
    picture = round(target, picture, smoothed)?;

    let narrow = p.f(10).clamp(0.001, 20.) * scale;
    let wide = narrow * p.f(9).max(1.);
    let blurs = [
        reach.edge as f32,
        (0.5 / (narrow * narrow)) as f32,
        (0.5 / (wide * wide)) as f32,
        0.,
    ];
    let opacity = if mode == 1 { 0. } else { p.f(12) * 0.01 };
    let rows = if opacity > 0. {
        let mut rect = slopes;
        rect.y0 -= reach.edge;
        rect.y1 += reach.edge;
        dispatch(
            target,
            "cartoon_rows",
            &picture,
            &picture,
            rect.intersect(&layer),
            &[blurs],
            Store::All,
        )?
    } else {
        picture.clone()
    };
    if mode != 2 {
        picture = round(target, picture, slopes.inflate(1))?;
    }
    let last = reach.shift == 0.;
    let shaded = dispatch(
        target,
        "cartoon_shade",
        &picture,
        &rows,
        slopes,
        &[
            blurs,
            [
                (5.42 - p.f(17)) as f32,
                (0.025 * p.f(16)) as f32,
                (200. - 2. * p.f(11)).max(0.) as f32,
                opacity as f32,
            ],
            [
                if mode == 2 {
                    0.
                } else {
                    p.f(5).max(2.) as f32 - 1.
                },
                10_f64.powf(0.12 * p.f(6) - 7.) as f32,
                flag(last),
                0.,
            ],
        ],
        if last { p.p.store() } else { Store::All },
    )?;
    if last {
        return Ok(shaded);
    }

    // The square's sides, at whole pixels: AE adds up eight points 3.5 pixels to
    // either side, those at the ends by half.
    let mut side = [0_f64; 5];
    for i in 0..8 {
        let at = (f64::from(i) - 3.5) * scale;
        let weight = if matches!(i, 0 | 7) { 0.5 } else { 1. } / 7.;
        let part = at - at.floor();
        for (pixel, part) in [(at.floor(), 1. - part), (at.floor() + 1., part)] {
            side[(pixel.abs() as usize).min(4)] += weight * part;
        }
    }
    // (Those but the middle one are read twice.)
    let [middle, near @ ..] = side.map(|v| v as f32);
    let sides = dispatch(
        target,
        "cartoon_sides",
        &shaded,
        &shaded,
        moved.inflate(5).intersect(&slopes),
        &[near.map(|v| v * 0.5), [middle, 0., 0., 0.]],
        Store::All,
    )?;
    let far = 3.5 * scale;
    dispatch(
        target,
        "cartoon_finish",
        &shaded,
        &sides,
        out,
        &[[
            cartoon_gain(p) as f32,
            far.floor() as f32,
            far.fract() as f32,
            reach.shift as f32,
        ]],
        p.p.store(),
    )
}

fn roughen(
    target: &mut dyn EffectTarget,
    input: &GpuImage,
    out: IRect,
    p: Params<'_>,
) -> Result<GpuImage, RenderError> {
    let border = rough_border(p);
    if border == 0. {
        return Ok(input.clone());
    }
    let soft = blur::plan_shape(
        blur::Shape::Boxes,
        input.rect,
        rough_sigma(p),
        Edge::Transparent,
        out,
    )
    .encode(target, input)?;
    let point = pos(p, 7, [0.; 2]).map(|v| v as f32);
    let stretch = 2.0_f64.powf(p.f(6).clamp(-100., 100.) / 25.);
    // The noise's cells are parts of the layer's height (AE).
    let height = layer(p.p, input.rect).height() as f64;
    let space = (height * std::f64::consts::SQRT_2 * p.f(5).clamp(10., 1000.) * 1e-4) as f32;
    // A new value every 90 degrees, as in Fractal Noise.
    let turns = p.f(9) / 360.;
    let (phase, period) = if p.b(12) {
        let cycle = p.f(13).clamp(1., 88.).round();
        ((turns / cycle).rem_euclid(1.) * cycle * 4., cycle * 4.)
    } else {
        (turns * 4., 0.)
    };
    dispatch(
        target,
        "rough_output",
        input,
        &soft,
        out,
        &[
            [
                (1. + 0.1 * p.f(3).max(0.) * p.f(5).clamp(10., 1000.)) as f32,
                p.f(3) as f32,
                p.f(4) as f32,
                p.popup(1) as f32,
            ],
            [
                point[0],
                point[1],
                space * stretch.max(1.) as f32,
                space / stretch.min(1.) as f32,
            ],
            [p.f(8) as f32, phase as f32, period as f32, p.f(14) as f32],
            color(p, 10),
        ],
        p.p.store(),
    )
}

fn radial_shadow(
    target: &mut dyn EffectTarget,
    input: &GpuImage,
    out: IRect,
    p: Params<'_>,
) -> Result<GpuImage, RenderError> {
    let [x, y] = pos(p, 3, rect_point(layer(p.p, input.rect), 0.25));
    let sigma = shadow_sigma(p);
    let sharp = blur::radius(sigma) == 0;
    // Shadow Only: the last of these steps makes the result.
    let only = p.b(8);
    let how = |last: bool| if last { p.p.store() } else { Store::All };
    let projected = dispatch(
        target,
        "radial_shadow_project",
        input,
        input,
        blur::plan_gaussian(IRect::EMPTY, [sigma; 2], Edge::Transparent, out).read,
        &[
            [x as f32, y as f32, shadow_zoom(p) as f32, p.f(2) as f32],
            color(p, 1),
            [if p.popup(6) == 2 { p.f(7) as f32 } else { 0. }, 0., 0., 0.],
        ],
        how(only && sharp),
    )?;
    let soft = if sharp {
        projected
    } else {
        blur::plan_gaussian(projected.rect, [sigma; 2], Edge::Transparent, out)
            .stored(how(only))
            .encode(target, &projected)?
    };
    if only {
        return Ok(soft);
    }
    dispatch(
        target,
        "radial_shadow_over",
        input,
        &soft,
        out,
        &[],
        p.p.store(),
    )
}
