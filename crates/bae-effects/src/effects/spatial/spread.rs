//! Whose colours are under what is transparent when Unsharp Mask blurs a layer
//! (spread.wgsl).

use super::*;
use crate::blur::Givers;
use crate::gpu::{
    self, Binding, Kernel, KernelKey, KernelSource, Resource, Runtime, UniformWriter,
};
use bae_gpu::wgpu;
use bae_render::ImageAlpha;
use std::sync::Arc;

const UNIFORM_SIZE: u32 = 48;
/// Invocations to a line.
const PARTS: u32 = 256;
/// Pixels to each side that can lend a pixel their colour: all there are at
/// 8 bpc, where alpha loses 1/255 a pixel.
pub(super) const REACH: i32 = 255;

/// Four columns at a time: most of the time is reading the layer.
const COLUMNS: &str = "
alias Keys = vec4<u32>;
alias Heights = vec4<i32>;
alias Kept = vec2<u32>;
const BLOCK: i32 = 10;
fn kept(h: Heights) -> Kept {
    let v = vec4<u32>(h);
    return v.xy | (v.zw << vec2<u32>(16u));
}
fn unkept(v: Kept) -> Heights {
    return Heights(vec4<u32>(v & vec2<u32>(65535u), v >> vec2<u32>(16u)));
}
fn count() -> i32 { return u.size.y; }
fn alpha(x: i32, y: i32) -> f32 { return textureLoad(src, u.origin + vec2<i32>(x, y), 0).a; }
// The picture's columns only: `between` is as wide as it.
fn heights(line: i32, i: i32) -> Heights {
    if i < u.picture.y || i >= u.picture.w { return Heights(0); }
    let x = 4 * line;
    let y = i - u.picture.y;
    let a = vec4<f32>(alpha(x, y), alpha(x + 1, y), alpha(x + 2, y), alpha(x + 3, y));
    return Heights(round(saturate(a) * u.steps));
}
fn store(line: i32, i: i32, giver: Keys, height: Heights) {
    let x = 4 * line;
    let width = u.picture.z - u.picture.x;
    let at = i * width + x;
    let v = (Keys(height) << Keys(15u)) | giver;
    between[at] = v.x;
    if x + 1 < width { between[at + 1] = v.y; }
    if x + 2 < width { between[at + 2] = v.z; }
    if x + 3 < width { between[at + 3] = v.w; }
}
";
const ROWS: &str = "
alias Keys = u32;
alias Heights = i32;
alias Kept = i32;
const BLOCK: i32 = 8;
fn kept(h: Heights) -> Kept { return h; }
fn unkept(v: Kept) -> Heights { return v; }
fn count() -> i32 { return u.size.x; }
fn column(line: i32, i: i32) -> u32 {
    return between[line * (u.picture.z - u.picture.x) + i - u.picture.x];
}
fn heights(line: i32, i: i32) -> Heights {
    if i < u.picture.x || i >= u.picture.z { return 0; }
    return i32(column(line, i) >> 15u);
}
// (One with nothing in reach gives itself: outside the picture that is the
// picture's nearest, which is as transparent from there.)
fn store(line: i32, i: i32, giver: Keys, height: Heights) {
    let x = clamp(i32(giver), u.picture.x, u.picture.z - 1);
    let y = clamp(i32(column(line, x) & 32767u), u.picture.y, u.picture.w - 1);
    givers[line * u.size.x + i] = (u32(x) << 15u) | u32(y);
}
";

fn kernel(rt: &Runtime, columns: bool) -> Result<Arc<Kernel>, RenderError> {
    let key = KernelKey {
        owner: "bae.effects/spread".into(),
        entry: if columns { "columns" } else { "rows" }.into(),
        variant: 0,
    };
    rt.kernel(&key, || {
        let (label, part) = match columns {
            true => ("bae.effects.spread columns", COLUMNS),
            false => ("bae.effects.spread rows", ROWS),
        };
        Ok(KernelSource {
            label,
            wgsl: [part, bae_gpu::wgsl!("spread.wgsl")].concat(),
            entry: "main",
            bindings: vec![
                (0, Binding::Uniform(UNIFORM_SIZE)),
                (1, Binding::Texture),
                (2, Binding::ReadWriteBuffer),
                (3, Binding::ReadWriteBuffer),
            ],
            workgroup: [PARTS, 1, 1],
        })
    })
}

pub(super) fn prewarm(rt: &Runtime) -> Result<(), RenderError> {
    kernel(rt, true)?;
    kernel(rt, false).map(|_| ())
}

/// Which pixel of `input` each pixel of `area` around it has its colour from:
/// its own where all of it is opaque (`None`).
pub(super) fn encode(
    target: &mut dyn EffectTarget,
    params: &EffectParams<'_>,
    input: &GpuImage,
    area: IRect,
) -> Result<Option<Givers>, RenderError> {
    if input.rect.is_empty() || input.alpha == ImageAlpha::Opaque && area == input.rect {
        return Ok(None);
    }
    let steps = if params.float || params.sixteen_bpc {
        32768.
    } else {
        255.
    };
    let rt = gpu::runtime(target.gpu());
    let [w, h] = area.size().map(u64::from);
    let columns = 4 * u64::from(input.rect.width()) * h;
    let between = rt.scratch("bae.effects.spread columns", columns);
    let buffer = rt.scratch("bae.effects.spread", 4 * w * h);
    let pass = target.compute_pass();
    record(&rt, pass, input, area, steps, &between, &buffer)?;
    let step = 1. / steps;
    Ok(Some(Givers { buffer, step }))
}

fn record(
    rt: &Runtime,
    pass: &mut wgpu::ComputePass<'_>,
    input: &GpuImage,
    area: IRect,
    steps: f32,
    between: &wgpu::Buffer,
    givers: &wgpu::Buffer,
) -> Result<(), RenderError> {
    let [w, h] = area.size();
    let r = input.rect;
    let picture = [
        r.x0 - area.x0,
        r.y0 - area.y0,
        r.x1 - area.x0,
        r.y1 - area.y0,
    ];
    let mut u = UniformWriter::with_size(UNIFORM_SIZE as usize);
    u.i32s(0, &[w as i32, h as i32])
        .i32s(8, &input.origin.map(|v| v as i32))
        .i32s(16, &picture)
        .f32(32, steps);
    let offset = gpu::push_uniform(rt, &u);
    for (columns, lines) in [(true, r.width().div_ceil(4)), (false, h)] {
        let kernel = kernel(rt, columns)?;
        let group = rt.bind_group(
            &kernel,
            &[
                Resource::Uniform,
                Resource::View(&input.view),
                Resource::Buffer(between),
                Resource::Buffer(givers),
            ],
        );
        gpu::dispatch(pass, &kernel, &group, &[offset], [PARTS * lines, 1]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Along one line, there and back: each pixel's giver and its height there.
    fn line(heights: &[i32]) -> Vec<(usize, i32)> {
        let mut out: Vec<_> = heights.iter().copied().enumerate().collect();
        for i in 1..out.len() {
            let (giver, height) = out[i - 1];
            if height - 1 > out[i].1 {
                out[i] = (giver, height - 1);
            }
        }
        for i in (1..out.len()).rev() {
            let (giver, height) = out[i];
            if height - 1 > out[i - 1].1 {
                out[i - 1] = (giver, height - 1);
            }
        }
        out
    }

    /// Lines too long for one block of an invocation, for one stretch, ends
    /// that are no multiple of anything, and pictures with room around them.
    #[test]
    fn every_pixel_has_the_giver_a_walk_there_and_back_finds() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let rt = gpu::runtime(&gpu);
        let most = gpu.limits().max_texture_dimension_2d as usize;
        // The area, and the columns and rows of it the picture is.
        for (w, h, steps, across, down) in [
            (301, 7, 255, 0..301, 0..7),
            (6, 299, 255, 0..6, 0..299),
            (2563, 5, 32768, 0..2563, 0..5),
            (3, 2561, 255, 0..3, 0..2561),
            (most, 2, 32768, 0..most, 0..2),
            (5, most, 32768, 0..5, 0..most),
            (701, 9, 255, 290..351, 3..8),
            (11, 640, 255, 2..9, 300..340),
            (900, 6, 32768, 0..13, 5..6),
        ] {
            let inside = |x: usize, y: usize| across.contains(&x) && down.contains(&y);
            let mut seed = 7u32;
            let mut random = || {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                seed >> 16
            };
            // Mostly nothing, with colours from anywhere on the way.
            let levels = if steps == 255 { 255 } else { 1024 };
            let heights: Vec<i32> = (0..w * h)
                .map(|i| match random() % 40 {
                    0 if inside(i % w, i / w) => {
                        (random() % (levels + 1)) as i32 * (steps / levels as i32)
                    }
                    _ => 0,
                })
                .collect();
            let bytes: Vec<u8> = (0..w * h)
                .filter(|i| inside(i % w, i / w))
                .flat_map(|i| [0., 0., 0., heights[i] as f32 / steps as f32])
                .flat_map(|v| half::f16::from_f32(v).to_le_bytes())
                .collect();
            let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: across.len() as u32,
                    height: down.len() as u32,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: crate::IMAGE_USAGE,
                view_formats: &[],
            });
            let region = bae_gpu::transfer::TextureRegion::full(&texture);
            bae_gpu::transfer::upload_texture(&gpu, &texture, region, &bytes).unwrap();
            let [x0, x1] = [across.start, across.end].map(|v| v as i32);
            let [y0, y1] = [down.start, down.end].map(|v| v as i32);
            let rect = IRect::new(x0, y0, x1, y1);
            let area = IRect::from_size(w as u32, h as u32);
            let image = crate::Standalone::image(texture, rect, ImageAlpha::Premultiplied);
            let size = 4 * (w * h) as u64;
            let buffer = |usage| {
                rt.device.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size,
                    usage,
                    mapped_at_creation: false,
                })
            };
            let between = buffer(wgpu::BufferUsages::STORAGE);
            let givers = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
            let read = buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
            let mut encoder = rt.device.create_command_encoder(&Default::default());
            let mut pass = encoder.begin_compute_pass(&Default::default());
            let steps = steps as f32;
            record(&rt, &mut pass, &image, area, steps, &between, &givers).unwrap();
            drop(pass);
            encoder.copy_buffer_to_buffer(&givers, 0, &read, 0, size);
            rt.submit(encoder.finish());
            read.slice(..)
                .map_async(wgpu::MapMode::Read, |r| r.unwrap());
            gpu.wait_idle().unwrap();

            let columns: Vec<Vec<_>> = (0..w)
                .map(|x| line(&(0..h).map(|y| heights[y * w + x]).collect::<Vec<_>>()))
                .collect();
            let mapped = read.slice(..).get_mapped_range().unwrap();
            for (y, row) in mapped.chunks_exact(4 * w).enumerate() {
                let expected = line(&columns.iter().map(|c| c[y].1).collect::<Vec<_>>());
                for (x, (bytes, (giver, _))) in row.as_chunks().0.iter().zip(expected).enumerate() {
                    let found = u32::from_le_bytes(*bytes);
                    let giver = giver.clamp(across.start, across.end - 1);
                    let row = columns[giver][y].0.clamp(down.start, down.end - 1);
                    let expected = (giver << 15 | row) as u32;
                    assert_eq!(found, expected, "{w}x{h}, pixel {x}, {y}");
                }
            }
        }
    }
}
