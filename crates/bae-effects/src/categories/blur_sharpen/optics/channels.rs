//! Channel Blur, as AE 26.2.1 draws it (`tests/ae/categories/blur-sharpen.md`): the alpha
//! first; then each colour, laid over the new alpha, with its own blur. Its blur is AE's old
//! one, three boxes over each other ([`super::CROSS_BOX`]).

use bae_render::{GpuImage, IRect, RenderError};

use super::{CROSS_BOX, Shader, near};
use crate::{EffectTarget, blur, params::Params};

/// How far a channel's blur of `radius` pixels reaches.
pub(super) fn reach(radius: f64) -> i32 {
    let [x, y] = blur::box_reach([radius / CROSS_BOX; 2], 3);
    x.max(y).max(2)
}

/// `input`, all its channels blurred by `radius` pixels.
fn blurred(
    target: &mut dyn EffectTarget,
    v: Params<'_>,
    input: &GpuImage,
    radius: f64,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    let axes = [v.popup(6) != 3, v.popup(6) != 2];
    if radius >= CROSS_BOX {
        let edge = match v.b(5) {
            true => blur::Edge::Repeat,
            false => blur::Edge::Transparent,
        };
        let boxes = axes.map(|on| f64::from(on) * radius / CROSS_BOX);
        return blur::plan_box(input.rect, boxes, 3, edge, roi).encode(target, input);
    }
    // Where the boxes would not reach the next pixel: how much it counts, read off AE's.
    let next = near(radius);
    let second = 0.26 * (radius - 1.).max(0.);
    let all = 1. + 2. * (next + second);
    let weights = [1., next, second].map(|w| (w / all) as f32);
    let mut image = input.clone();
    for (axis, _) in axes.into_iter().enumerate().filter(|(_, on)| *on) {
        // The lines across read above and below what is drawn.
        let rect = match axis {
            0 if axes[1] => roi.inflate(2),
            _ => roi,
        };
        let step = [0, axis as u32];
        let shader = shader!("channels");
        image = shader.dispatch_at("main", target, v, rect, &image, [], step, |u, header| {
            u.f32s(header + 232 * 16, &weights);
        })?;
    }
    Ok(image)
}

pub(super) fn render(
    target: &mut dyn EffectTarget,
    v: Params<'_>,
    input: &GpuImage,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    // (Less than a tenth of a pixel changes nothing.)
    let radii = [1, 2, 3, 4].map(|id| match v.f(id) * v.p.scale {
        r if r < 0.1 => 0.,
        r => r,
    });
    let colors = radii[..3].iter().copied().fold(0., f64::max);
    if roi.is_empty() || colors + radii[3] <= 0. {
        return Ok(input.clone());
    }
    let mut picture = crate::common::premultiplied(target, input)?;
    if radii[3] > 0. {
        // The colours read the new alpha around what is drawn.
        let around = match colors > 0. {
            true => roi.inflate(reach(colors) + 2),
            false => roi,
        };
        let around = match v.b(5) {
            true => around.intersect(&input.rect),
            false => around,
        };
        let alpha = blurred(target, v, &picture, radii[3], around)?;
        let shader = shader!("cover");
        if colors <= 0. {
            return shader.dispatch_last(target, v, roi, input, [Some(&alpha)], [0, 0]);
        }
        picture = shader.dispatch(target, v, around, input, [Some(&alpha)], [0, 0])?;
    }
    // One picture for each blur there is.
    let mut made: Vec<(f64, GpuImage)> = Vec::new();
    let mut which = 0;
    for (color, &radius) in radii[..3].iter().enumerate().filter(|(_, r)| **r > 0.) {
        let at = match made.iter().position(|(r, _)| *r == radius) {
            Some(at) => at,
            None => {
                let image = blurred(target, v, &picture, radius, roi)?;
                made.push((radius, image));
                made.len() - 1
            }
        };
        which |= (at as u32 + 1) << (2 * color);
    }
    let image = |i: usize| made.get(i).map(|(_, image)| image);
    let maps = [image(0), image(1), image(2)];
    shader!("channels").dispatch_last(target, v, roi, &picture, maps, [1, which])
}
