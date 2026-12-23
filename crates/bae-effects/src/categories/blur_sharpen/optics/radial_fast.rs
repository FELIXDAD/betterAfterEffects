//! CC Radial Fast Blur, line by line from the centre out as After Effects does it.
use super::*;
use crate::gpu::{self, Binding, Kernel, KernelKey, KernelSource, Resource, Runtime};
use bae_gpu::wgpu;

const BYTES: u32 = 96;
/// Of one pass, as in the shader: lines, and pixels a workgroup finishes of each.
const RINGS: i32 = 64;
const TILE: i32 = 64;

fn kernel(rt: &Runtime, format: wgpu::TextureFormat) -> Result<Arc<Kernel>, RenderError> {
    let key = KernelKey {
        owner: "bae.effects.radial-fast".into(),
        entry: "main".into(),
        variant: gpu::format_key(format),
    };
    rt.kernel(&key, || {
        Ok(KernelSource {
            label: "bae.effects.radial-fast",
            wgsl: [common::STORED, bae_gpu::wgsl!("radial_fast.wgsl")]
                .concat()
                .replace("WORKING_FORMAT", blur::format_name(format)?),
            entry: "main",
            bindings: vec![
                (0, Binding::Uniform(BYTES)),
                (1, Binding::Texture),
                (2, Binding::Storage(format)),
                (3, Binding::ReadWriteBuffer),
            ],
            workgroup: [1, 1, 1],
        })
    })
}

pub(super) fn prewarm(rt: &Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    kernel(rt, format).map(|_| ())
}

/// `center` in `input`'s pixels, the first one's centre at its corner; `layer` is all
/// the layer covers.
pub(super) fn render(
    target: &mut dyn EffectTarget,
    v: Params<'_>,
    input: &GpuImage,
    roi: IRect,
    layer: IRect,
    center: [f64; 2],
) -> Result<GpuImage, RenderError> {
    let rt = gpu::runtime(target.gpu());
    let kernel = kernel(&rt, target.format())?;
    let out = target.allocate(roi, input.pixel_scale)?;
    // The centre stays in the layer.
    let center = [
        center[0].clamp(f64::from(layer.x0), f64::from(layer.x1 - 1)),
        center[1].clamp(f64::from(layer.y0), f64::from(layer.y1 - 1)),
    ];
    let [x, y] = center.map(|c| c.floor() as i32);
    let field = input
        .rect
        .union(&roi)
        .union(&IRect::new(x, y, x + 2, y + 2));
    let [width, height] = field.size().map(|s| s as i32);
    let stride = width.max(height);
    let size = 2 * 4 * 16 * stride as u64;
    let lines = rt.scratch("bae.effects.radial-fast", size);
    let steps = (1. / v.p.scale).round().max(1.);
    let keep = (v.f(2).clamp(0., 100.) * 0.01).powf(0.1 * steps);
    let place = |r: IRect| [r.x0 - field.x0, r.y0 - field.y0];
    let local = [
        center[0] - f64::from(field.x0),
        center[1] - f64::from(field.y0),
    ];
    let group = rt.bind_group(
        &kernel,
        &[
            Resource::Uniform,
            Resource::View(&input.view),
            Resource::View(&out.view),
            Resource::Buffer(&lines),
        ],
    );
    let ends = [
        local[0],
        f64::from(width) - 1. - local[0],
        local[1],
        f64::from(height) - 1. - local[1],
    ];
    let rings = ends.into_iter().fold(0., f64::max).ceil() as i32;
    let pass = target.compute_pass();
    pass.set_pipeline(&kernel.pipeline);
    for block in 0..((rings + RINGS - 1) / RINGS).max(1) {
        // Only as wide as the lines are by now.
        let reach = f64::from(RINGS * (block + 1) + 2);
        let part = |center: f64, size: i32| {
            let first = (center - reach).max(0.) as i32 / TILE;
            let last = ((center + reach) as i32).min(size - 1) / TILE;
            (first, last - first + 1)
        };
        let (columns, rows) = (part(local[0], width), part(local[1], height));
        let mut u = gpu::UniformWriter::with_size(BYTES as usize);
        u.i32s(0, &input.origin.map(|o| o as i32))
            .i32s(8, &place(input.rect))
            .i32s(16, &input.rect.size().map(|s| s as i32))
            .i32s(24, &[width, height])
            .i32s(32, &place(roi))
            .i32s(40, &[roi.x1 - field.x0, roi.y1 - field.y0])
            .i32s(48, &local.map(|c| c.floor() as i32))
            .f32(56, keep as f32)
            .i32s(60, &[steps as i32, block, v.popup(3) as i32])
            .i32s(72, &[columns.0, rows.0])
            .u32(80, v.p.store() as u32)
            .i32s(84, &[stride])
            .f32s(88, &center.map(|c| c.rem_euclid(1.) as f32));
        let offset = gpu::push_uniform(&rt, &u);
        pass.set_bind_group(0, &group, &[offset]);
        pass.dispatch_workgroups(columns.1.max(rows.1) as u32, 4, 1);
    }
    Ok(out)
}
