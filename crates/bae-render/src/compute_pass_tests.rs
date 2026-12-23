//! Work recorded after effect dispatches on the frame's shared compute pass
//! (a colour conversion, a nested context as frame blending makes) comes
//! after those dispatches: the context ends the pass before handing out its
//! encoder.

use std::sync::Arc;

use bae_gpu::{GpuContext, wgpu};

use crate::color_pass::{ColorPasses, Limit, Prepared, common_transforms};
use crate::error::RenderError;
use crate::geom::IRect;
use crate::source::{EncodeContext, GpuImage};
use crate::testing::{read_pixels, with_encode_context};

const RECT: IRect = IRect::new(-3, 2, 13, 10);

/// Fills its target with a gradient (premultiplied, opaque).
const FILL: &str = r"
@group(0) @binding(0) var out: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(out);
    if id.x >= size.x || id.y >= size.y {
        return;
    }
    let p = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(size);
    textureStore(out, id.xy, vec4<f32>(p.x, p.y, 0.6, 1.0));
}
";

fn fill_pipeline(gpu: &GpuContext) -> wgpu::ComputePipeline {
    let device = gpu.device();
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("bae-render.test.fill"),
        source: wgpu::ShaderSource::Wgsl(FILL.into()),
    });
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("bae-render.test.fill"),
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    })
}

/// A new image filled by a dispatch on the context's compute pass.
fn fill(
    ctx: &mut EncodeContext<'_>,
    pipeline: &wgpu::ComputePipeline,
) -> Result<GpuImage, RenderError> {
    let image = ctx.allocate(RECT, 1.0)?;
    let group = ctx
        .gpu
        .device()
        .create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&image.view),
            }],
        });
    let size = image.texture.size();
    let pass = ctx.compute_pass();
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, &group, &[]);
    pass.dispatch_workgroups(size.width.div_ceil(8), size.height.div_ceil(8), 1);
    Ok(image)
}

fn pixels(gpu: &Arc<GpuContext>, image: &GpuImage) -> Vec<[u32; 4]> {
    read_pixels(gpu, image)
        .unwrap()
        .into_iter()
        .map(|p| p.map(f32::to_bits))
        .collect()
}

#[test]
fn colour_conversion_and_frame_blend_after_dispatches_follow_them() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let pipeline = fill_pipeline(&gpu);
    let passes = Arc::new(ColorPasses::default());
    let transform = &common_transforms()[0];
    let prepared = Prepared::new(gpu.device(), gpu.queue(), transform, Limit::None);

    // One encoder: dispatch, convert; dispatch, convert in a nested context
    // (the way frame blending runs its effect).
    let (converted, nested) = with_encode_context(&gpu, |ctx| {
        let first = fill(ctx, &pipeline)?;
        let converted = passes.convert(ctx, &first, &prepared)?;
        let second = fill(ctx, &pipeline)?;
        let mut inner = ctx.nested(&[], &[]);
        let nested = passes.convert(&mut inner, &second, &prepared)?;
        Ok((converted, nested))
    })
    .unwrap();

    // The same steps, each submitted on its own.
    let first = with_encode_context(&gpu, |ctx| fill(ctx, &pipeline)).unwrap();
    let alone = with_encode_context(&gpu, |ctx| passes.convert(ctx, &first, &prepared)).unwrap();
    let second = with_encode_context(&gpu, |ctx| fill(ctx, &pipeline)).unwrap();
    let nested_alone = with_encode_context(&gpu, |ctx| {
        passes.convert(&mut ctx.nested(&[], &[]), &second, &prepared)
    })
    .unwrap();

    let expected = pixels(&gpu, &alone);
    assert!(
        expected.iter().all(|p| f32::from_bits(p[3]) == 1.0),
        "the conversion saw the filled image"
    );
    assert_eq!(pixels(&gpu, &converted), expected);
    assert_eq!(pixels(&gpu, &nested), pixels(&gpu, &nested_alone));
    assert_eq!(pixels(&gpu, &nested_alone), expected);
}
