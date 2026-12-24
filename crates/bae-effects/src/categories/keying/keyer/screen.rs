//! Screen-matte extraction, spatial cleanup and final colour on the render grid.
use super::{Shader, filter, image_grid, mask};
use crate::{EffectTarget, blur, params::Params};
use bae_render::{GpuImage, IRect, RenderError};

fn sigma(v: Params<'_>, id: u32) -> f64 {
    v.f(id) * v.p.scale * 0.5
}

/// Screen Softness, measured in AE 26.2.1: three box passes of radius
/// Softness / 3 (fractional end taps), not a Gaussian.
fn softness(v: Params<'_>) -> f64 {
    v.f(16).max(0.) * v.p.scale / 3.
}

fn gaussian_read(roi: IRect, sigma: f64) -> IRect {
    blur::plan_gaussian(roi, [sigma; 2], blur::Edge::Repeat, roi).read
}

// Repeat, reflect and wrap can sample the cropped interior from an exterior tile.
fn crop_read(v: Params<'_>, roi: IRect, layer: IRect) -> IRect {
    if layer.is_empty() {
        return roi;
    }
    let axis = |min: i32, max: i32, origin: i32, size: u32, id: u32, mode: u32| {
        let pos = |id| f64::from(origin) + f64::from(size) * v.f(id) * 0.01;
        let a = pos(id).floor() as i32;
        let b = pos(id + 1).ceil() as i32;
        if v.popup(mode) > 1 && (min < a || max > b) {
            (min.min(a), max.max(b))
        } else {
            (min, max)
        }
    };
    let (x0, x1) = axis(roi.x0, roi.x1, layer.x0, layer.width(), 75, 71);
    let (y0, y1) = axis(roi.y0, roi.y1, layer.y0, layer.height(), 77, 72);
    IRect::new(x0, y0, x1, y1)
}

struct Matte {
    sample: IRect,
    extrema_out: IRect,
    raw: IRect,
    /// Shrink/Grow then the despots: (radius in render px, dilate).
    operations: Vec<(f64, bool)>,
}

/// AE 26.2.1's matte morphology is round and antialiased: a pixel at distance d
/// counts with weight clamp(r + 1 - d, 0, 1). Reach in whole pixels.
fn reach(r: f64) -> i32 {
    (r + 1.).ceil() as i32
}

/// Up to this reach (radius 8) every texel in it is read, at most 19 x 19.
/// Beyond it the time grows with log2(radius) only: per pair of the eight
/// levels, jump flooding takes log2(reach) + 3 passes of nine reads and the
/// last one 38.
const DIRECT_REACH: i32 = 9;
const LEVEL_PAIRS: u32 = 4;
const FIRST: u32 = 1 << 31;

/// One round dilation (or erosion) of the alpha of `image` by `radius` texels
/// over `out`. `image` has to cover `out` grown by the reach, within the layer.
fn morphology(
    target: &mut dyn EffectTarget,
    v: Params<'_>,
    image: &GpuImage,
    out: IRect,
    radius: f64,
    dilate: bool,
) -> Result<GpuImage, RenderError> {
    let shader = shader!("keylight");
    let settings = |pair: u32| {
        let last = pair + 1 == LEVEL_PAIRS;
        move |w: &mut crate::gpu::UniformWriter, header: usize| {
            w.f32s(
                header + 200 * 16,
                &[
                    radius as f32,
                    f32::from(u8::from(dilate)),
                    pair as f32,
                    f32::from(u8::from(last)),
                ],
            );
        }
    };
    let reach = reach(radius);
    if reach <= DIRECT_REACH {
        return shader.dispatch_at("main", target, v, out, image, [], [3, 0], settings(0));
    }
    // Each level's nearest site: the best texel at that level or above is
    // around it, so the result is exact on a hard matte and, on a grey one, at
    // most one level step (1/8) low where grey plateaus meet.
    let region = out.inflate(reach).intersect(&image_rect(image));
    let mut best: Option<GpuImage> = None;
    for pair in 0..LEVEL_PAIRS {
        let set = settings(pair);
        // Steps from reach.next_power_of_two() down to 1, and 1 again (JFA+1).
        // The first step reads the matte itself (high bit).
        let mut step = (reach as u32).next_power_of_two();
        let mut sites =
            shader.dispatch_at("main", target, v, region, image, [], [5, step | FIRST], set)?;
        while step > 1 {
            step /= 2;
            sites = shader.dispatch_at("main", target, v, region, &sites, [], [5, step], set)?;
        }
        sites = shader.dispatch_at("main", target, v, region, &sites, [], [5, 1], set)?;
        let aux = [Some(&sites), best.as_ref()];
        best = Some(shader.dispatch_at("main", target, v, out, image, aux, [6, 0], set)?);
        // A 4K frame takes about 25 ms per pair on an Apple M6: submit each
        // one so that a slow adapter stays clear of the driver's timeout.
        target.flush();
    }
    Ok(best.expect("at least one level pair"))
}

fn image_rect(image: &GpuImage) -> IRect {
    image_grid::pixel_rect(image.rect, 1. / image.pixel_scale)
}

impl Matte {
    fn new(v: Params<'_>, roi: IRect, domain: IRect) -> Self {
        let bounded = |r: IRect| {
            if domain.is_empty() {
                r
            } else {
                r.intersect(&domain)
            }
        };
        let sample = bounded(crop_read(v, roi, domain));
        let px = |id| v.f(id) * v.p.scale;
        let grow = px(15);
        let black = px(17).max(0.);
        let white = px(18).max(0.);
        let operations: Vec<_> = [
            (grow.abs(), grow > 0.),
            (black, true),
            (black, false),
            (white, false),
            (white, true),
        ]
        .into_iter()
        .filter(|&(r, _)| r > 0.)
        .collect();
        let extrema_out = bounded(sample.inflate(3 * softness(v).ceil() as i32));
        let edge_width = ((v.f(54) + v.f(55).abs()) * v.p.scale).ceil() as i32;
        let raw = bounded(
            extrema_out
                .inflate(operations.iter().map(|&(r, _)| reach(r)).sum())
                .union(&gaussian_read(sample, sigma(v, 14)))
                .union(&sample.inflate(edge_width)),
        );
        Self {
            sample,
            extrema_out,
            raw,
            operations,
        }
    }
}

pub(super) fn read(v: Params<'_>, roi: IRect) -> IRect {
    let layer = image_grid::layer_rect(v.p);
    if v.popup(2) <= 2 {
        return crop_read(v, roi, layer);
    }
    let matte = Matte::new(v, roi, layer);
    gaussian_read(matte.raw, sigma(v, 10)).union(&roi)
}

fn gaussian(
    target: &mut dyn EffectTarget,
    image: &GpuImage,
    sigma: f64,
    out: IRect,
    edge: blur::Edge,
) -> Result<GpuImage, RenderError> {
    if blur::radius(sigma) == 0 {
        return Ok(image.clone());
    }
    let bounds = image_grid::pixel_rect(image.rect, 1. / image.pixel_scale);
    filter(
        target,
        image,
        blur::plan_gaussian(bounds, [sigma; 2], edge, out),
    )
}

// Source layers and masks may arrive at a different texel density. The
// source (`colour`) is blurred as opaque straight colour with black beyond the
// layer, as Screen Pre-blur in AE 26.2.1; masks keep their edge pixels.
fn preblur(
    target: &mut dyn EffectTarget,
    v: Params<'_>,
    image: &GpuImage,
    amount: f64,
    roi: IRect,
    colour: bool,
) -> Result<Option<GpuImage>, RenderError> {
    if blur::radius(amount) == 0 {
        return Ok(None);
    }
    let grid = image_grid::grid_scale(v.p, image);
    let bounds = image_grid::pixel_rect(image.rect, 1. / grid);
    let read = gaussian_read(roi, amount).intersect(&bounds);
    if read.is_empty() {
        return Ok(None);
    }
    let index = u32::from(colour);
    let sampled = shader!("keylight").dispatch(target, v, read, image, [None; 3], [2, index])?;
    let edge = if colour {
        blur::Edge::Transparent
    } else {
        blur::Edge::Repeat
    };
    gaussian(target, &sampled, amount, roi, edge).map(Some)
}

pub(super) fn encode(
    target: &mut dyn EffectTarget,
    v: Params<'_>,
    input: &GpuImage,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    let shader = shader!("keylight");
    if v.popup(2) <= 2 {
        return shader.dispatch_last(target, v, roi, input, [None; 3], [0, 0]);
    }
    let layer = image_grid::layer_rect(v.p);
    let domain = if layer.is_empty() {
        image_grid::pixel_rect(input.rect, 1. / input.pixel_scale)
    } else {
        layer
    };
    let matte = Matte::new(v, roi, domain);
    if matte.raw.is_empty() {
        return shader.dispatch_last(target, v, roi, input, [None; 3], [0, 0]);
    }
    let mut masks = [None, None];
    for (i, id) in [23, 31].into_iter().enumerate() {
        if let Some(image) = mask(v.p, id).and_then(|m| target.effect_mask(&m)).cloned() {
            let blurred = preblur(target, v, &image, sigma(v, id + 1), matte.raw, false)?;
            masks[i] = Some(blurred.unwrap_or(image));
        }
    }
    let blurred = preblur(target, v, input, sigma(v, 10), matte.raw, true)?;
    let source = blurred.as_ref().unwrap_or(input);
    let raw = shader.dispatch(
        target,
        v,
        matte.raw,
        source,
        [masks[0].as_ref(), masks[1].as_ref(), Some(input)],
        [1, u32::from(blurred.is_some())],
    )?;
    let mut extrema = raw.clone();
    let mut remaining: i32 = matte.operations.iter().map(|&(r, _)| reach(r)).sum();
    for &(r, dilate) in &matte.operations {
        remaining -= reach(r);
        let out = matte.extrema_out.inflate(remaining).intersect(&domain);
        extrema = morphology(target, v, &extrema, out, r, dilate)?;
    }
    let screen = if softness(v) > 0. {
        let bounds = image_grid::pixel_rect(extrema.rect, 1. / extrema.pixel_scale);
        let plan = blur::plan_box(
            bounds,
            [softness(v); 2],
            3,
            blur::Edge::Repeat,
            matte.sample,
        );
        filter(target, &extrema, plan)?
    } else {
        extrema
    };
    let rollback = if v.f(14) > 0. {
        Some(gaussian(
            target,
            &raw,
            sigma(v, 14),
            matte.sample,
            blur::Edge::Repeat,
        )?)
    } else {
        None
    };
    shader.dispatch_last(
        target,
        v,
        roi,
        input,
        [Some(&raw), Some(&screen), rollback.as_ref()],
        [0, 0],
    )
}
