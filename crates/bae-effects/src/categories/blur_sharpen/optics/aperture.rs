//! Wide blurs run their neighborhood passes on a globally aligned half-size grid.
use super::{Mode, Shader, image_grid};
use crate::{EffectTarget, params::Params};
use bae_render::{EffectParams, GpuImage, IRect, RenderError};

pub(super) const HALF_RADIUS: f64 = 16.;

fn half_rect(r: IRect) -> IRect {
    IRect::new(
        r.x0.div_euclid(2),
        r.y0.div_euclid(2),
        (r.x1 + 1).div_euclid(2),
        (r.y1 + 1).div_euclid(2),
    )
}

pub(super) fn render(
    target: &mut dyn EffectTarget,
    v: Params<'_>,
    mode: Mode,
    input: &GpuImage,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    let radius = v.f(1) * v.p.scale;
    if roi.is_empty() || radius <= 0. {
        return Ok(input.clone());
    }
    let shader = shader!("bilateral");
    let grid = image_grid::grid_scale(v.p, input);
    let smart = u32::from(mode == Mode::Smart);
    // Smart Blur's edge modes find edges at full resolution: a half-size grid
    // loses thin lines and makes the edge width jump at the switch radius.
    let edges = mode == Mode::Smart && v.popup(3) > 1;
    if radius < HALF_RADIUS || edges {
        return shader.dispatch_last(target, v, roi, input, [], [smart, 0]);
    }
    let low_params = EffectParams {
        scale: v.p.scale * 0.5,
        ..*v.p
    };
    let working = image_grid::half_level(target, input, IRect::EMPTY, grid, true)?;
    let stage = Params::new(v.def, &low_params);
    let out = half_rect(roi).inflate(1);
    let filtered = shader.dispatch(target, stage, out, &working, [], [smart, 0])?;
    shader.dispatch_last(
        target,
        v,
        roi,
        input,
        [Some(&filtered), Some(&working)],
        [smart, 1],
    )
}
