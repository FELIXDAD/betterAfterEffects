//! The blurs that keep edges, Bilateral Blur and Smart Blur, as AE 26.2.1 draws them
//! (`tests/ae/categories/blur-sharpen.md`): along the lines, then along the columns, each pixel
//! by what it has in common with the one in the middle.

use bae_render::{EffectParams, GpuImage, IRect, RenderError};

use super::{Shader, image_grid};
use crate::{EffectTarget, params::Params};

/// Blur radius from which on Bilateral Blur works on a picture half as large.
const WIDE: f64 = 13.;

/// How far around a pixel its colour comes from, in render pixels.
pub(super) fn bilateral_reach(v: Params<'_>) -> f64 {
    let radius = v.f(1) * v.p.scale;
    // (And the pixels of the smaller picture around it.)
    1.3 * radius + 2. * (radius / WIDE).max(1.) + 2.
}

pub(super) fn bilateral(
    target: &mut dyn EffectTarget,
    v: Params<'_>,
    input: &GpuImage,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    let radius = v.f(1) * v.p.scale;
    if roi.is_empty() || radius <= 0. {
        return Ok(input.clone());
    }
    let shader = shader!("bilateral");
    let grid = image_grid::grid_scale(v.p, input);
    let source = image_grid::pixel_rect(input.rect, 1. / grid);
    let mut picture = shader.dispatch(target, v, source, input, [], [0, 0])?;
    let halvings = (radius / WIDE).log2().ceil().clamp(0., 8.) as i32;
    let mut drawn = roi;
    for _ in 0..halvings {
        picture = image_grid::half_level(target, &picture, IRect::EMPTY, grid, false)?;
        drawn = IRect::new(
            drawn.x0.div_euclid(2) - 1,
            drawn.y0.div_euclid(2) - 1,
            (drawn.x1 + 1).div_euclid(2) + 1,
            (drawn.y1 + 1).div_euclid(2) + 1,
        );
    }
    let smaller = EffectParams {
        scale: v.p.scale / f64::from(1 << halvings),
        ..*v.p
    };
    let level = Params::new(v.def, &smaller);
    let taps = (1.3 * radius / f64::from(1 << halvings)).ceil() as i32 + 1;
    let tall = drawn.inflate(taps);
    let tall = IRect::new(drawn.x0, tall.y0, drawn.x1, tall.y1);
    let across = shader.dispatch(target, level, tall, &picture, [Some(&picture)], [1, 0])?;
    let down = shader.dispatch(target, level, drawn, &across, [Some(&picture)], [1, 1])?;
    let maps = [Some(&picture), Some(&down)];
    shader.dispatch_last(target, v, roi, input, maps, [2, u32::from(halvings > 0)])
}

/// (Its blur hardly gets wider from a radius of 50 on.)
pub(super) const SMART_REACH: f64 = 22.;

pub(super) fn smart(
    target: &mut dyn EffectTarget,
    v: Params<'_>,
    input: &GpuImage,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    if roi.is_empty() || v.f(1) <= 0. {
        return Ok(input.clone());
    }
    let shader = shader!("smart");
    let tall = roi.inflate(SMART_REACH as i32);
    let tall = IRect::new(roi.x0, tall.y0, roi.x1, tall.y1);
    let across = shader.dispatch(target, v, tall, input, [Some(input)], [0, 0])?;
    let down = shader.dispatch(target, v, roi, input, [Some(&across)], [0, 1])?;
    shader.dispatch_last(target, v, roi, input, [Some(&down)], [1, 0])
}
