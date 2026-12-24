//! Drop Shadow of a picture that is opaque all over (rect_shadow.wgsl).

use super::*;
use crate::drawn;
use crate::gpu::{
    self, Binding, Kernel, KernelKey, KernelSource, Resource, Runtime, UniformWriter,
};
use bae_gpu::wgpu;
use std::sync::Arc;

/// How many sums the shader has.
const SUMS: usize = 256;
const HEAD: usize = 64;
const UNIFORM_SIZE: usize = HEAD + 4 * SUMS;

fn kernel(rt: &Runtime, format: wgpu::TextureFormat) -> Result<Arc<Kernel>, RenderError> {
    let key = KernelKey {
        owner: "bae.effects/rect_shadow".into(),
        entry: "main".into(),
        variant: gpu::format_key(format),
    };
    rt.kernel(&key, || {
        Ok(KernelSource {
            label: "bae.effects.rect_shadow",
            wgsl: [common::STORED, bae_gpu::wgsl!("rect_shadow.wgsl")]
                .concat()
                .replace("WORKING_FORMAT", blur::format_name(format)?),
            entry: "main",
            bindings: vec![
                (0, Binding::Uniform(UNIFORM_SIZE as u32)),
                (1, Binding::Texture),
                (2, Binding::Storage(format)),
            ],
            workgroup: [8, 8, 1],
        })
    })
}

pub(super) fn prewarm(rt: &Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    kernel(rt, format).map(|_| ())
}

/// What a [`Spatial`] shadow is drawn from.
pub(super) struct Shadow {
    /// Of each of its three boxes.
    pub radius: f64,
    pub offset: [f64; 2],
    /// Its opacity last.
    pub color: [f32; 4],
    pub only: bool,
}

/// `input`, each pixel of it opaque, over its shadow.
pub(super) fn encode(
    target: &mut dyn EffectTarget,
    input: &GpuImage,
    shadow: &Shadow,
    out: IRect,
    how: Store,
) -> Result<GpuImage, RenderError> {
    let rt = gpu::runtime(target.gpu());
    let kernel = kernel(&rt, target.format())?;
    let image = drawn::output(target, &kernel, out, input.pixel_scale)?;
    let picture = [out.x0 - input.rect.x0, out.y0 - input.rect.y0];
    let falls = [0, 1].map(|axis| picture[axis] - shadow.offset[axis] as i32);
    let (stride, sums) = sums(shadow.radius);
    let mut u = UniformWriter::with_size(UNIFORM_SIZE);
    u.i32s(0, &picture)
        .i32s(8, &falls)
        .i32s(16, &input.rect.size().map(|v| v as i32))
        .i32s(24, &input.origin.map(|v| v as i32))
        .f32s(32, &shadow.color)
        .f32(48, stride as f32)
        .u32(52, u32::from(shadow.only))
        .u32(56, how as u32)
        .f32s(HEAD, &sums);
    let offset = gpu::push_uniform(&rt, &u);
    let resources = [
        Resource::Uniform,
        Resource::View(&input.view),
        Resource::View(&image.view),
    ];
    drawn::run(target, &kernel, &resources, offset, &image, out.size());
    Ok(image)
}

/// How much of the blur of `shadow_radius` is up to every so many pixels from its
/// middle: how many, and the sums. What a straight line between two of them is
/// off by is below 1/50000.
fn sums(radius: f64) -> (usize, Vec<f32>) {
    let line = half_boxes(radius);
    let stride = line.len().div_ceil(SUMS - 1);
    let mut sums: Vec<f32> = line
        .iter()
        .scan(0.5 - 0.5 * line[0], |sum, weight| {
            *sum += weight;
            Some(*sum as f32)
        })
        .step_by(stride)
        .collect();
    sums.resize(SUMS, 1.0);
    (stride, sums)
}

/// Three boxes of radius `r` over each other, from their middle on.
fn half_boxes(r: f64) -> Vec<f64> {
    let (n, f) = (r.floor(), r.fract());
    let taps = n as i64 + i64::from(f > 0.0);
    let width = 2.0 * n + 1.0 + 2.0 * f;
    let mut line = vec![1.0];
    for _ in 0..3 {
        let up_to: Vec<f64> = std::iter::once(0.0)
            .chain(line.iter().scan(0.0, |sum, v| {
                *sum += v;
                Some(*sum)
            }))
            .collect();
        let up_to = |i: i64| up_to[i.clamp(0, line.len() as i64) as usize];
        let around = |i: i64, n: i64| up_to(i + n + 1) - up_to(i - n);
        line = (-taps..line.len() as i64 + taps)
            .map(|i| {
                let inner = around(i, n as i64);
                (inner + f * (around(i, n as i64 + 1) - inner)) / width
            })
            .collect();
    }
    line.split_off(line.len() / 2)
}
