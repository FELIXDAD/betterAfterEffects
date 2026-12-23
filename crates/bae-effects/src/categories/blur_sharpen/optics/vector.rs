//! CC Vector Blur: the way of every pixel, then the mean of the line it points along.
use super::*;
use crate::effects::cc_map::{self, Property};
use crate::gpu::{self, Kernel, Resource, Runtime, UniformWriter};
use bae_gpu::wgpu;

const WAY_BYTES: u32 = 112;
const LINE_BYTES: u32 = 96;
/// The most pixels a pass takes along a line.
const TAPS: f64 = 96.;

fn way_kernel(rt: &Runtime, format: wgpu::TextureFormat) -> Result<Arc<Kernel>, RenderError> {
    let source = bae_gpu::wgsl!("vector_way.wgsl");
    image_grid::kernel(rt, format, "bae.effects.vector-way", source, WAY_BYTES)
}

fn line_kernel(
    rt: &Runtime,
    format: wgpu::TextureFormat,
) -> Result<(Arc<Kernel>, bool), RenderError> {
    let source = bae_gpu::wgsl!("vector_line.wgsl");
    image_grid::kernel_filtered(rt, format, "bae.effects.vector-line", source, LINE_BYTES)
}

pub(super) fn prewarm(rt: &Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    way_kernel(rt, format)?;
    line_kernel(rt, format)?;
    cc_map::prewarm(rt)
}

/// Draws `kernel` over `roi` from two images.
fn pass(
    target: &mut dyn EffectTarget,
    (kernel, sampler): &(Arc<Kernel>, bool),
    images: [&GpuImage; 2],
    roi: IRect,
    grid: f64,
    mut u: UniformWriter,
) -> Result<GpuImage, RenderError> {
    let rt = gpu::runtime(target.gpu());
    let out = target.allocate(image_grid::pixel_rect(roi, grid), grid)?;
    for (i, image) in images.iter().enumerate() {
        image_grid::image_coords(&mut u, i * 32, image, grid);
    }
    u.i32s(64, &image_grid::rect4(roi));
    let bound = [
        Resource::Uniform,
        Resource::View(&images[0].view),
        Resource::View(&images[1].view),
        Resource::View(&out.view),
        Resource::LinearSampler,
    ];
    let group = rt.bind_group(kernel, &bound[..if *sampler { 5 } else { 4 }]);
    let offset = gpu::push_uniform(&rt, &u);
    gpu::dispatch(target.compute_pass(), kernel, &group, &[offset], roi.size());
    Ok(out)
}

pub(super) fn render(
    target: &mut dyn EffectTarget,
    v: Params<'_>,
    input: &GpuImage,
    map: &GpuImage,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    let p = v.p;
    let rt = gpu::runtime(target.gpu());
    let grid = image_grid::grid_scale(p, input);
    let property = Property {
        index: v.popup(6) as u32,
        surface: false,
        whole: false,
    };
    let map = cc_map::cc_map(target, p, input, map, property, v.f(7))?;
    // The lines leave the ROI.
    let reach = (v.f(2).abs() * p.scale).ceil() as i32 + 2;
    let near = roi.inflate(reach).intersect(&cc_map::layer_rect(p, input));
    let near = if near.is_empty() { roi } else { near };
    let mut u = UniformWriter::with_size(WAY_BYTES as usize);
    u.f32s(80, &[v.f(2) as f32, v.f(4) as f32])
        .f32s(88, &[v.f(3).to_radians() as f32, p.scale as f32])
        .u32(96, v.popup(1) as u32);
    let kernel = (way_kernel(&rt, target.format())?, false);
    let ways = pass(target, &kernel, [&map, input], near, grid, u)?;
    let kernel = line_kernel(&rt, target.format())?;
    let stride = (v.f(2).abs() * p.scale / TAPS).ceil().max(1.) as u32;
    let mut line = |target: &mut dyn EffectTarget, image: &GpuImage, short: bool, rect| {
        let mut u = UniformWriter::with_size(LINE_BYTES as usize);
        let store = if short { p.step() } else { p.store() };
        u.u32(80, v.popup(1) as u32)
            .u32(84, stride)
            .u32(88, u32::from(short))
            .u32(92, store as u32);
        pass(target, &kernel, [image, &ways], rect, grid, u)
    };
    if stride == 1 {
        return line(target, input, false, roi);
    }
    let short = line(target, input, true, near)?;
    line(target, &short, false, roi)
}
