//! CC Hair: hairs that lean where a map falls, and hang by their weight.
use super::solid::{BYTES, Shape, Solids};
use super::{Kind, MOST_AT_ONCE, Scene};
use crate::EffectTarget;
use crate::effects::cc_map::{self, Property};
use crate::gpu::UniformWriter;
use bae_model::Value;
use bae_render::{GpuImage, IRect, RenderError, effect::draws_at_most};

pub(super) fn render(
    target: &mut dyn EffectTarget,
    scene: &Scene<'_>,
    input: &GpuImage,
    map: Option<&GpuImage>,
    roi: IRect,
    solids: &Solids,
) -> Result<GpuImage, RenderError> {
    let p = scene.p;
    let scale = p.p.scale as f32;
    let [width, height] = scene.size.map(f64::from);
    let property = Property {
        index: p.popup(9) as u32,
        surface: true,
        whole: true,
    };
    let map = map.unwrap_or(input);
    let map = cc_map::cc_map(target, p.p, input, map, property, p.f(10))?;
    // Three pixels of the layer to one of Length.
    let length = p.f(1).max(0.);
    let thickness = p.f(2).max(0.);
    // A longer hair is heavier and gives way more easily, a thicker one is heavier
    // still; with Constant Mass it only gives way.
    let bend = match p.b(4) {
        true => 0.095 * (length.min(60.) / 20.).powf(1.75) * (length / 60.).max(1.),
        false => 0.18 * (length / 20.).powf(2.58) * thickness.powf(2.2),
    };
    let up = (p.f(19) * 0.01).clamp(-1., 1.);
    let (sin, cos) = p.f(20).to_radians().sin_cos();
    let flat = 1. - up.abs();
    let light = [sin * flat, -cos * flat, up];
    let norm = (flat * flat + up * up).sqrt();
    let light = light.map(|v| (v / norm) as f32);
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
    .f32s(
        40,
        &[
            scale,
            3. * length as f32,
            // (The thinnest are a little wider, as in AE.)
            (std::f64::consts::SQRT_2 * thickness + 0.1 * (2. - thickness).max(0.)) as f32,
            (p.f(3) * bend) as f32,
            p.f(7) as f32,
        ],
    )
    .u32(60, Kind::Hair.seed());
    // Density is how many go along the layer's longer side, whatever its size.
    let along = p.f(5).max(0.).round();
    let count = along * (along * width.min(height) / width.max(height)).floor();
    draws_at_most(p.p, u64::from(MOST_AT_ONCE), count as u64);
    let count = count.min(f64::from(MOST_AT_ONCE));
    let color = match p.value(14) {
        Some(Value::Color(c)) => *c,
        _ => [0., 0., 0., 1.],
    };
    u.f32s(
        64,
        &[color[0], color[1], color[2], p.f(15)].map(|v| v as f32),
    )
    .f32s(80, &light)
    .f32s(
        92,
        &[
            (0.02 * p.f(23)) as f32,
            (0.02 * p.f(24)) as f32,
            (0.02 * p.f(25)) as f32,
            (1. / p.f(26).max(0.001)) as f32,
            p.f(16).clamp(0., 1.) as f32,
            p.f(11).clamp(0., 1.) as f32,
            count as f32,
        ],
    );
    let area = (roi, input.pixel_scale);
    let pixels = 9. * length * thickness * f64::from(scale * scale);
    let what = (Shape::Hair, count as u32, pixels);
    solids.draw(target, what, &u.bytes, [input, &map], area)
}
