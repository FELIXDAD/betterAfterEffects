//! Helpers shared by the Rust effects.

use std::sync::Arc;

use bae_render::{GpuImage, IRect, ImageAlpha, RenderError, Store};

use crate::gpu::{self, Binding, KernelKey, KernelSource, Resource, UniformWriter};
use crate::target::EffectTarget;

const SOURCE: &str = bae_gpu::wgsl!("shaders/common.wgsl");
/// `fx_stored`: a result as 8, 16 or 32 bpc hold it ([`Store`]).
pub(crate) const STORED: &str = bae_gpu::wgsl!("shaders/stored.wgsl");

/// `input` as a premultiplied image: returned as is when it already is one,
/// converted on the GPU when it is straight or opaque (read where it sits in
/// its texture: a vector raster may be a part of the frame's atlas, see
/// `bae_render::Effect::premultiplies_input`).
pub(crate) fn premultiplied(
    target: &mut dyn EffectTarget,
    input: &GpuImage,
) -> Result<GpuImage, RenderError> {
    let mode = match input.alpha {
        ImageAlpha::Premultiplied => return Ok(input.clone()),
        ImageAlpha::Straight => 0,
        ImageAlpha::Opaque => 1,
    };
    convert(target, input, mode, Store::All)
}

/// A premultiplied `input` as `how` says.
pub(crate) fn stored(
    target: &mut dyn EffectTarget,
    input: &GpuImage,
    how: Store,
) -> Result<GpuImage, RenderError> {
    convert(target, input, 2, how)
}

fn convert(
    target: &mut dyn EffectTarget,
    input: &GpuImage,
    mode: u32,
    how: Store,
) -> Result<GpuImage, RenderError> {
    let rt = gpu::runtime(target.gpu());
    let format = target.format();
    let fmt = crate::blur::format_name(format)?;
    let key = KernelKey {
        owner: Arc::from("bae.effects/common"),
        entry: Arc::from("to_premultiplied"),
        variant: crate::gpu::format_key(format),
    };
    let kernel = rt.kernel(&key, || {
        Ok(KernelSource {
            label: "bae.effects.common",
            wgsl: [STORED, SOURCE].concat().replace("WORKING_FORMAT", fmt),
            entry: "to_premultiplied",
            bindings: vec![
                (0, Binding::Uniform(32)),
                (1, Binding::Texture),
                (2, Binding::Storage(format)),
            ],
            workgroup: [8, 8, 1],
        })
    })?;
    let out = target.allocate(input.rect, input.pixel_scale)?;
    let mut w = UniformWriter::with_size(32);
    let [width, height] = input.texel_size();
    let r = IRect::from_size(width, height);
    w.i32s(0, &[r.x0, r.y0, r.x1, r.y1])
        .u32(16, mode)
        .u32(20, how as u32)
        .u32(24, input.origin[0])
        .u32(28, input.origin[1]);
    let offset = gpu::push_uniform(&rt, &w);
    let group = rt.bind_group(
        &kernel,
        &[
            Resource::Uniform,
            Resource::View(&input.view),
            Resource::View(&out.view),
        ],
    );
    let pass = target.compute_pass();
    gpu::dispatch(pass, &kernel, &group, &[offset], r.size());
    Ok(out)
}

/// `image` under the shared Gaussian (repeat edges) of `radius` space pixels,
/// run in texture coordinates and placed back on the layer.
pub(crate) fn blurred(
    target: &mut dyn EffectTarget,
    image: &GpuImage,
    radius: f64,
) -> Result<GpuImage, RenderError> {
    let sigma = radius * 0.5 / image.pixel_scale;
    if crate::blur::radius(sigma) == 0 {
        return Ok(image.clone());
    }
    whole(target, image, |rect| {
        crate::blur::plan_gaussian(rect, [sigma; 2], crate::blur::Edge::Repeat, rect)
    })
}

/// `image` under the feather of AE's oldest effects, `radius` and one pixel more
/// wide. Beside it is nothing: its edges are only less opaque.
pub(crate) fn feathered(
    target: &mut dyn EffectTarget,
    image: &GpuImage,
    radius: f64,
) -> Result<GpuImage, RenderError> {
    if radius <= 0. {
        return Ok(image.clone());
    }
    let reach = radius / image.pixel_scale + 1.;
    whole(target, image, |rect| {
        crate::blur::plan_feather(rect, reach, rect)
    })
}

/// All of `image` through a blur of its texels.
pub(crate) fn whole(
    target: &mut dyn EffectTarget,
    image: &GpuImage,
    plan: impl FnOnce(IRect) -> crate::blur::Plan,
) -> Result<GpuImage, RenderError> {
    let mut local = premultiplied(target, image)?;
    let [w, h] = local.texel_size();
    local.rect = IRect::from_size(w, h);
    local.pixel_scale = 1.;
    let mut result = plan(local.rect).encode(target, &local)?;
    result.rect = image.rect;
    result.pixel_scale = image.pixel_scale;
    Ok(result)
}
