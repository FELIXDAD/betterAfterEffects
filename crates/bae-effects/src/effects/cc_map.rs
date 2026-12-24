//! What the CC effects read of another layer: its Property, stretched to their own
//! layer and softened.
use bae_gpu::wgpu;
use bae_render::{EffectParams, GpuImage, IRect, RenderError, effect::Store};

use super::image_grid;
use crate::gpu::{self, Kernel, Resource, Runtime, UniformWriter};
use crate::{EffectTarget, blur, target::InFormat};

const BYTES: u32 = 64;
/// Half floats have eight steps of a 16-bit picture near white: 256 colours or a hard
/// edge picked by them would show it.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

fn kernel(rt: &Runtime) -> Result<std::sync::Arc<Kernel>, RenderError> {
    let source = bae_gpu::wgsl!("../shaders/cc_map.wgsl");
    image_grid::kernel_with_inputs(rt, FORMAT, "bae.effects.cc-map", source, BYTES, 1)
}

pub(crate) fn prewarm(rt: &Runtime) -> Result<(), RenderError> {
    kernel(rt)?;
    blur::prewarm_smooth(rt, FORMAT)
}

/// What of a layer counts: an entry of the CC effects' Property menu.
#[derive(Clone, Copy)]
pub(crate) struct Property {
    pub index: u32,
    /// The layer is a surface: Luminance and Lightness are its colours' own, however
    /// transparent they are.
    pub surface: bool,
    /// Of an 8-bit picture Luminance and Lightness are cut to whole numbers.
    pub whole: bool,
}

/// The layer's rectangle in render pixels.
pub(crate) fn layer_rect(p: &EffectParams<'_>, input: &GpuImage) -> IRect {
    if p.layer_bounds.is_empty() {
        image_grid::pixel_rect(input.rect, 1. / image_grid::grid_scale(p, input))
    } else {
        image_grid::layer_rect(p)
    }
}

/// `property` of `map`, which lies on all of the layer `input` is of, in its red alone;
/// under a blur of `softness` pixels of the layer.
pub(crate) fn cc_map(
    target: &mut dyn EffectTarget,
    p: &EffectParams<'_>,
    input: &GpuImage,
    map: &GpuImage,
    property: Property,
    softness: f64,
) -> Result<GpuImage, RenderError> {
    let grid = image_grid::grid_scale(p, input);
    let rect = layer_rect(p, input);
    let map = crate::common::premultiplied(target, map)?;
    let [width, height] = rect.size();
    let target = &mut InFormat(target, FORMAT);
    let mut out = target.allocate(IRect::from_size(width, height), 1.)?;
    let mut u = UniformWriter::with_size(BYTES as usize);
    image_grid::image_coords(&mut u, 0, &map, map.pixel_scale);
    u.u32(32, width).u32(36, height);
    u.u32(40, property.index)
        .u32(44, u32::from(property.surface))
        .f32(
            48,
            if property.whole && p.store() == Store::Whole8 {
                255.
            } else {
                0.
            },
        );
    let rt = gpu::runtime(target.gpu());
    let kernel = kernel(&rt)?;
    let offset = gpu::push_uniform(&rt, &u);
    let group = rt.bind_group(
        &kernel,
        &[
            Resource::Uniform,
            Resource::View(&map.view),
            Resource::View(&out.view),
        ],
    );
    gpu::dispatch(
        target.compute_pass(),
        &kernel,
        &group,
        &[offset],
        [width, height],
    );
    if softness > 0. {
        out = blur::plan_smooth(out.rect, softness / grid + 1., out.rect).encode(target, &out)?;
    }
    out.rect = image_grid::pixel_rect(rect, grid);
    out.pixel_scale = grid;
    Ok(out)
}
