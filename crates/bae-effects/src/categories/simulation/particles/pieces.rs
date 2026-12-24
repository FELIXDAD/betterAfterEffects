//! CC Pixel Polly: the picture in pieces that are thrown, fall and turn.
use super::solid::{BYTES, Shape, Solids};
use super::{Kind, Scene};
use crate::EffectTarget;
use crate::gpu::UniformWriter;
use bae_render::{GpuImage, IRect, RenderError};

pub(super) fn render(
    target: &mut dyn EffectTarget,
    scene: &Scene<'_>,
    input: &GpuImage,
    roi: IRect,
    solids: &Solids,
) -> Result<GpuImage, RenderError> {
    let p = scene.p;
    let scale = p.p.scale as f32;
    let [width, height] = scene.size.map(f64::from);
    // Half of a piece; the first one's middle is the layer's corner.
    let half = p.f(7).round().max(1.);
    let object = p.popup(8);
    let triangles = object < 3;
    let columns = if triangles {
        width / half + 2.
    } else {
        (width + half) / (2. * half) + 1.
    } as u32;
    let rows = ((height + half) / (2. * half) + 1.) as u32;
    let seconds = p.p.time.as_seconds() - p.f(10);
    let diagonal = width.hypot(height);
    let center = (p.p.point(4)).map_or(scene.size.map(|size| 0.5 * size), |at| {
        [0, 1].map(|i| at[i] as f32 - scene.origin[i])
    });
    let gravity = p.f(2);
    let mut u = UniformWriter::with_size(BYTES as usize);
    u.f32s(
        0,
        &[
            roi.x0 as f32 / scale - scene.origin[0],
            roi.y0 as f32 / scale - scene.origin[1],
            roi.width() as f32 / scale,
            roi.height() as f32 / scale,
            scene.origin[0] * scale - input.rect.x0 as f32,
            scene.origin[1] * scale - input.rect.y0 as f32,
            input.rect.width() as f32,
            input.rect.height() as f32,
        ],
    )
    .f32s(32, &scene.size)
    .f32s(40, &center)
    .f32s(
        48,
        &[
            scale,
            half as f32,
            (0.0025 * diagonal * p.f(1) * seconds) as f32,
            (0.5 * diagonal * gravity * gravity.abs() * seconds * seconds) as f32,
            (p.f(3).to_radians() * seconds) as f32,
            p.f(5) as f32,
            p.f(6) as f32,
        ],
    )
    .u32(76, Kind::Polly.seed())
    .u32(80, columns)
    .u32(84, u32::from(triangles))
    .u32(88, u32::from(matches!(object, 1 | 4)));
    // (The third is the line between the two kinds: nothing is drawn.)
    let count = if object == 3 { 0 } else { columns * rows };
    let area = (roi, input.pixel_scale);
    let across = 2. * half * f64::from(scale);
    let what = (Shape::Piece, count, across * across);
    solids.draw(target, what, &u.bytes, [input; 2], area)
}
