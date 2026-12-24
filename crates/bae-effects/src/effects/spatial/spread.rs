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

const UNIFORM_SIZE: u32 = 32;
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
fn heights(line: i32, i: i32) -> Heights {
    let x = 4 * line;
    let a = vec4<f32>(alpha(x, i), alpha(x + 1, i), alpha(x + 2, i), alpha(x + 3, i));
    return Heights(round(saturate(a) * u.steps));
}
fn store(line: i32, i: i32, giver: Keys, height: Heights) {
    let x = 4 * line;
    let at = i * u.size.x + x;
    let v = (Keys(height) << Keys(15u)) | giver;
    between[at] = v.x;
    if x + 1 < u.size.x { between[at + 1] = v.y; }
    if x + 2 < u.size.x { between[at + 2] = v.z; }
    if x + 3 < u.size.x { between[at + 3] = v.w; }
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
fn heights(line: i32, i: i32) -> Heights {
    return i32(between[line * u.size.x + i] >> 15u);
}
fn store(line: i32, i: i32, giver: Keys, height: Heights) {
    let row = between[line * u.size.x + i32(giver)] & 32767u;
    givers[line * u.size.x + i] = (giver << 15u) | row;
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
            wgsl: [part, crate::wgsl!("spread.wgsl").text()].concat(),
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

/// Which pixel of `input` each of them has its colour from: its own where all
/// of it is opaque (`None`).
pub(super) fn encode(
    target: &mut dyn EffectTarget,
    params: &EffectParams<'_>,
    input: &GpuImage,
) -> Result<Option<Givers>, RenderError> {
    if params.input_opaque || input.alpha == ImageAlpha::Opaque || input.rect.is_empty() {
        return Ok(None);
    }
    let steps = if params.float || params.sixteen_bpc {
        32768.
    } else {
        255.
    };
    let rt = gpu::runtime(target.gpu());
    let [w, h] = input.rect.size();
    let size = 4 * u64::from(w) * u64::from(h);
    let between = rt.scratch("bae.effects.spread columns", size);
    let buffer = rt.scratch("bae.effects.spread", size);
    record(&rt, target.compute_pass(), input, steps, &between, &buffer)?;
    let step = 1. / steps;
    Ok(Some(Givers { buffer, step }))
}

fn record(
    rt: &Runtime,
    pass: &mut wgpu::ComputePass<'_>,
    input: &GpuImage,
    steps: f32,
    between: &wgpu::Buffer,
    givers: &wgpu::Buffer,
) -> Result<(), RenderError> {
    let [w, h] = input.rect.size();
    let mut u = UniformWriter::with_size(UNIFORM_SIZE as usize);
    u.i32s(0, &[w as i32, h as i32])
        .i32s(8, &input.origin.map(|v| v as i32))
        .f32(16, steps);
    let offset = gpu::push_uniform(rt, &u);
    for (columns, lines) in [(true, w.div_ceil(4)), (false, h)] {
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

    /// Lines too long for one block of an invocation, for one stretch, and
    /// ends that are no multiple of anything.
    #[test]
    fn every_pixel_has_the_giver_a_walk_there_and_back_finds() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let rt = gpu::runtime(&gpu);
        let most = gpu.limits().max_texture_dimension_2d as usize;
        for (w, h, steps) in [
            (301, 7, 255),
            (6, 299, 255),
            (2563, 5, 32768),
            (3, 2561, 255),
            (most, 2, 32768),
            (5, most, 32768),
        ] {
            let mut seed = 7u32;
            let mut random = || {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                seed >> 16
            };
            // Mostly nothing, with colours from anywhere on the way.
            let levels = if steps == 255 { 255 } else { 1024 };
            let heights: Vec<i32> = (0..w * h)
                .map(|_| match random() % 40 {
                    0 => (random() % (levels + 1)) as i32 * (steps / levels as i32),
                    _ => 0,
                })
                .collect();
            let bytes: Vec<u8> = heights
                .iter()
                .flat_map(|&v| [0., 0., 0., v as f32 / steps as f32])
                .flat_map(|v| half::f16::from_f32(v).to_le_bytes())
                .collect();
            let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: w as u32,
                    height: h as u32,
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
            let rect = IRect::from_size(w as u32, h as u32);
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
            record(&rt, &mut pass, &image, steps as f32, &between, &givers).unwrap();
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
                    let expected = (giver << 15 | columns[giver][y].0) as u32;
                    assert_eq!(found, expected, "{w}x{h}, pixel {x}, {y}");
                }
            }
        }
    }
}
