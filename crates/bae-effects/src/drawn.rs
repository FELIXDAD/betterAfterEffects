//! Kernels as draws on Apple's GPUs ([`bae_gpu::draws`]): [`run`] draws images
//! big enough for that ([`output`]).

use std::sync::Arc;

use bae_gpu::{draws, wgpu};
use bae_render::{GpuImage, IRect, RenderError};

use crate::gpu::{Binding, Kernel, KernelSource, Resource, Runtime};
use crate::target::EffectTarget;

/// Kernels that store through a function, by label and entry point: the
/// invocation's own pixel all the same.
const OWN_PIXEL: &[(&str, &[&str])] = &[
    (
        "bae.effects.blur",
        &[
            "downsample",
            "halve",
            "halve_filtered",
            "upsample",
            "enlarge",
            "still",
        ],
    ),
    (
        "bae.effects.spatial",
        &[
            "directional",
            "radial",
            "cc_radial",
            "mosaic_output",
            "matte_choke",
            "wipe_matte",
            "wipe_apply",
            "emboss",
            "cartoon_code",
            "cartoon_smooth",
            "cartoon_rows",
            "cartoon_shade",
            "cartoon_sides",
            "cartoon_finish",
            "tile_resize",
            "motion_tile",
            "radial_shadow_project",
            "radial_shadow_over",
        ],
    ),
];

/// A kernel's fragment shader.
#[derive(Debug)]
pub(crate) struct Twin {
    source: KernelSource,
    made: draws::Later<Pipeline>,
}

#[derive(Debug)]
struct Pipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
}

impl Twin {
    pub fn new(source: KernelSource) -> Option<Self> {
        let wgsl = fragment_shader(&source)?;
        Some(Self {
            source: KernelSource { wgsl, ..source },
            made: draws::Later::default(),
        })
    }

    fn compile(&self, rt: &Runtime) -> Option<Pipeline> {
        let src = &self.source;
        let mut bindings = src.bindings.clone();
        bindings.retain(|(_, b)| reads(*b));
        let layout = rt.layout(src.label, &bindings, wgpu::ShaderStages::FRAGMENT);
        let format = src.bindings.iter().find_map(|(_, b)| match b {
            Binding::Storage(format) => Some(*format),
            _ => None,
        })?;
        let constants = rt.constants(&src.wgsl);
        let module = || rt.module(src);
        draws::pipeline(&rt.device, src.label, module, &layout, &constants, format)
            .inspect_err(|e| tracing::error!("{} ({}), drawn: {e}", src.label, src.entry))
            .ok()
            .map(|pipeline| Pipeline { pipeline, layout })
    }
}

/// Whether a draw has `binding`: what it writes is its attachment.
fn reads(binding: Binding) -> bool {
    !matches!(binding, Binding::Storage(_))
}

/// An image over `rect` for `kernel` to write with [`run`]: in the working
/// format, like [`EffectTarget::allocate`].
pub(crate) fn output(
    target: &mut dyn EffectTarget,
    kernel: &Arc<Kernel>,
    rect: IRect,
    pixel_scale: f64,
) -> Result<GpuImage, RenderError> {
    let format = target.format();
    output_format(target, kernel, rect, pixel_scale, format)
}

/// [`output`] in another format.
pub(crate) fn output_format(
    target: &mut dyn EffectTarget,
    kernel: &Arc<Kernel>,
    rect: IRect,
    pixel_scale: f64,
    format: wgpu::TextureFormat,
) -> Result<GpuImage, RenderError> {
    let rt = crate::gpu::runtime(target.gpu());
    let [w, h] = bae_render::source::texels_for(rect, pixel_scale);
    let drawn = draws::wanted(
        kernel,
        u64::from(w) * u64::from(h),
        |kernel| Some(&kernel.twin.as_ref()?.made),
        move |kernel| kernel.twin.as_ref()?.compile(&rt),
    );
    if drawn {
        target.allocate_drawn(rect, pixel_scale, format)
    } else {
        target.allocate_format(rect, pixel_scale, format)
    }
}

/// Runs `kernel` on `resources` (in binding order) and the uniform at `offset`
/// for the `size` pixels from the corner of `out`, which is from [`output`] or
/// one that takes storage writes: drawn if `out` can only be drawn into.
pub(crate) fn run(
    target: &mut dyn EffectTarget,
    kernel: &Kernel,
    resources: &[Resource<'_>],
    offset: u32,
    out: &GpuImage,
    size: [u32; 2],
) {
    let rt = crate::gpu::runtime(target.gpu());
    let stored = (out.texture.usage()).contains(wgpu::TextureUsages::STORAGE_BINDING);
    let twin = (kernel.twin.as_ref())
        .filter(|_| !stored)
        .and_then(|twin| twin.made.get());
    let Some(twin) = twin else {
        let group = rt.bind_group(kernel, resources);
        crate::gpu::dispatch(target.compute_pass(), kernel, &group, &[offset], size);
        return;
    };
    if size.contains(&0) {
        return;
    }
    let group = rt.bind(&twin.layout, &kernel.bindings, resources, reads);
    draws::draw(
        target.encoder(),
        "bae.effects.drawn",
        &twin.pipeline,
        &group,
        &[offset],
        &out.view,
        size,
    );
}

/// `source`'s entry point as a fragment shader, if it only ever stores the
/// invocation's own pixel of its one image.
fn fragment_shader(source: &KernelSource) -> Option<String> {
    let mut images = source.bindings.iter().filter_map(|(slot, b)| match b {
        Binding::Storage(_) => Some(*slot),
        _ => None,
    });
    let slot = images.next().filter(|_| images.next().is_none())?;
    let buffers = |(_, b): &(u32, Binding)| *b == Binding::ReadWriteBuffer;
    if source.workgroup[2] != 1 || source.bindings.iter().any(buffers) {
        return None;
    }
    let known = |(label, entries): &(&str, &[&str])| {
        *label == source.label && entries.contains(&source.entry)
    };
    let known = OWN_PIXEL.iter().any(known);
    let wgsl = &source.wgsl;
    draws::fragment_shader(wgsl, slot, source.entry, |store, id, body| {
        let own = ["{}.xy", "vec2i({}.xy)", "vec2<i32>({}.xy)"].map(|own| own.replace("{}", id));
        known || draws::stores_only(wgsl, store, &own, body)
    })
}
