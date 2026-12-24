//! CC Glue Gun: a stroke that follows a point, of blobs that run together as those of CC
//! Mr. Mercury do.
use super::{Kind, Scene, engine::Engine, surface};
use crate::gpu::{self, UniformWriter};
use crate::{EffectTarget, common, params::Params};
use bae_gpu::wgpu::{self, util::DeviceExt};
use bae_model::{EffectDef, Time, Value};
use bae_render::{EffectParams, GpuImage, IRect, RenderError};

/// The style `draw.wgsl` draws a blob in, and that it is one of this effect's.
const FIELD: f32 = 12.;

/// Which frames of the layer's time the stroke at `p` goes through: from the first, or as far
/// back as Time Span has it.
fn frames(p: &EffectParams<'_>, span: f64) -> std::ops::RangeInclusive<i64> {
    let rate = p.frame_rate.as_f64();
    let frame = |seconds: f64| (seconds * rate + 1e-6).floor().max(0.) as i64;
    let now = p.time.as_seconds();
    let first = if span > 0. { frame(now - span) } else { 0 };
    first..=frame(now)
}

/// When Brush Position is asked for.
pub(crate) fn times(p: &EffectParams<'_>, span: f64) -> Vec<Time> {
    let rate = p.frame_rate.as_f64();
    let frames = frames(p, span);
    // (An hour is as far back as it goes.)
    let first = (*frames.start()).max(*frames.end() - 200_000);
    (first..=*frames.end())
        .map(|f| Time::from_seconds(f as f64 / rate))
        .collect()
}

/// Where the blobs are along `path`, frame by frame: as many to a frame as there are
/// hundredths of `density` in its length, one at least, on whole pixels.
fn blobs(path: &[[f64; 2]], density: f64, begins: bool) -> Vec<[f64; 2]> {
    let mut at = Vec::new();
    // One more where it begins.
    if begins || path.iter().all(|p| *p == path[0]) {
        at.extend(path.first().map(|p| p.map(f64::floor)));
    }
    for pair in path.windows(2) {
        let [from, to] = [pair[0], pair[1]];
        let way = [to[0] - from[0], to[1] - from[1]];
        let length = way[0].hypot(way[1]);
        if length <= 0. {
            continue;
        }
        let count = (length * density * 0.01).clamp(1., 4096.) as usize;
        at.extend((0..count).map(|i| {
            let part = i as f64 / count as f64;
            [0, 1].map(|k| (from[k] + way[k] * part).floor())
        }));
    }
    at
}

pub(crate) fn render(
    def: &EffectDef,
    target: &mut dyn EffectTarget,
    params: &EffectParams<'_>,
    input: &GpuImage,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    crate::target::in_texel_space(target, params, input, roi, |target, input, roi| {
        draw(def, target, params, input, roi)
    })
}

fn draw(
    def: &EffectDef,
    target: &mut dyn EffectTarget,
    params: &EffectParams<'_>,
    input: &GpuImage,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    let out = IRect::new(roi.x0 - 1, roi.y0 - 1, roi.x1, roi.y1).intersect(&input.rect);
    if out.is_empty() {
        return Ok(input.clone());
    }
    let p = Params::new(def, params);
    let scene = Scene::of(p, input);
    let input = common::premultiplied(target, input)?;
    let origin = scene.origin.map(f64::from);
    let here = params
        .point(1)
        .unwrap_or_else(|| [0, 1].map(|k| origin[k] + f64::from(scene.size[k]) * 0.5));
    let mut path: Vec<[f64; 2]> = params
        .parameter_samples
        .iter()
        .filter_map(|s| match s.values.iter().find(|(id, _)| *id == 1)?.1 {
            Value::Vec2(xy) => Some(xy),
            _ => None,
        })
        .collect();
    if path.is_empty() {
        path.push(here);
    }
    for at in &mut path {
        *at = [at[0] - origin[0], at[1] - origin[1]];
    }
    let unit = 0.002 * f64::from(scene.size[0].hypot(scene.size[1]));
    let reach = unit * p.f(2);
    let strength = p.f(6) * 0.01;
    let wobble = (p.popup(8) == 2).then(|| [p.f(9) * unit, p.f(10) * unit]);
    let phase = 1.25 * params.time.as_seconds() * p.f(11) * 0.01;
    let mut sprites: Vec<u8> = Vec::new();
    let mut count = 0;
    for (i, at) in blobs(&path, p.f(3), *frames(params, p.f(4)).start() == 0)
        .into_iter()
        .enumerate()
    {
        let off = wobble.map_or([0.; 2], |size| wobbled(i as u32, phase, size));
        let [x, y] = [at[0] + off[0] + 0.5, at[1] + off[1] + 0.5];
        let r = reach as f32;
        let place = [x as f32, y as f32, r, 0., 0., r, 0., 0.];
        let look = [0., 0., FIELD, 0., 0., 1., 1., strength as f32];
        sprites.extend(place.into_iter().chain(look).flat_map(f32::to_ne_bytes));
        count += 1;
    }
    let field = target.allocate_format(out, input.pixel_scale, wgpu::TextureFormat::Rgba16Float)?;
    let rt = gpu::runtime(target.gpu());
    let engine = Engine::get(&rt)?;
    let buffer = rt
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("glue gun blobs"),
            contents: &sprites,
            usage: wgpu::BufferUsages::VERTEX,
        });
    let side = (2. * reach).max(1.);
    let area = side.min(f64::from(out.width())) * side.min(f64::from(out.height()));
    let at_once = (600e6 / area).clamp(1., 8192.) as u32;
    let frame = surface::frame(Kind::Glue, &scene, &input, out, &[]);
    let config = UniformWriter::with_size(super::CONFIG_BYTES);
    engine.add_up(
        target,
        &rt,
        &input,
        &field,
        [&config, &frame],
        (&buffer, count),
        at_once,
    )?;
    surface::composite(Kind::Glue, target, &scene, &input, &field)
}

/// Wobbly: how far off a blob is. Each swings to and fro by itself, some a little and some
/// nearly twice as wide as they are asked to, in the units of Stroke Width.
fn wobbled(id: u32, phase: f64, size: [f64; 2]) -> [f64; 2] {
    let random = |n: u32| {
        let mut x = id.wrapping_mul(0x9e37_79b9).wrapping_add(n);
        x = (x ^ (x >> 16)).wrapping_mul(0x7feb_352d);
        x = (x ^ (x >> 15)).wrapping_mul(0x846c_a68b);
        f64::from(x ^ (x >> 16)) / f64::from(u32::MAX)
    };
    let swing =
        |k: u32| 1.77 * random(2 * k) * (phase + std::f64::consts::TAU * random(2 * k + 1)).sin();
    [size[0] * swing(0), size[1] * swing(1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As in After Effects 26.2.1: where the blobs of a point that goes 16 pixels a frame are.
    #[test]
    fn blobs_are_where_ae_has_them() {
        let path: Vec<_> = (0..3).map(|i| [100. + 16. * f64::from(i), 180.]).collect();
        let at =
            |density| -> Vec<f64> { blobs(&path, density, true).iter().map(|p| p[0]).collect() };
        assert_eq!(at(1.), [100., 100., 116.]);
        assert_eq!(at(12.), [100., 100., 116.]);
        assert_eq!(at(13.), [100., 100., 108., 116., 124.]);
        assert_eq!(at(20.), [100., 100., 105., 110., 116., 121., 126.]);
        // It stands still: one.
        assert_eq!(blobs(&[[5.5, 6.]; 4], 25., false), [[5., 6.]]);
        assert_eq!(blobs(&path, 1., false), [[100., 180.], [116., 180.]]);
    }
}
