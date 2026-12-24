//! Layer-space GPU filters and their AE parameter mappings.
mod definitions;
use crate::effects::sampled::{Sampled, Shader, Viewed, unchanged};
use crate::{Builtin, gpu, rust_builtin};
use bae_gpu::wgpu;
use bae_render::RenderError;
pub(crate) use definitions::entries;
use std::sync::Arc;
static CC_SPHERE: Shader = Shader {
    label: "bae.effects/cc_sphere",
    source: &[
        bae_gpu::wgsl!("../../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("../../../shaders/layer_sampling.wgsl"),
        bae_gpu::wgsl!("projection.wgsl"),
        bae_gpu::wgsl!("cc_sphere.wgsl"),
    ],
};
static CC_CYLINDER: Shader = Shader {
    label: "bae.effects/cc_cylinder",
    source: &[
        bae_gpu::wgsl!("../../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("../../../shaders/layer_sampling.wgsl"),
        bae_gpu::wgsl!("projection.wgsl"),
        bae_gpu::wgsl!("cc_cylinder.wgsl"),
    ],
};
static CC_SPOTLIGHT: Shader = Shader {
    label: "bae.effects/cc_spotlight",
    source: &[
        bae_gpu::wgsl!("../../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("../../../shaders/layer_sampling.wgsl"),
        bae_gpu::wgsl!("cc_spotlight.wgsl"),
    ],
};

pub(crate) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    for shader in [&CC_SPHERE, &CC_CYLINDER, &CC_SPOTLIGHT] {
        shader.kernel(rt, format)?;
    }
    Ok(())
}

fn source_bounds(v: crate::params::Params<'_>, roi: bae_render::IRect) -> bae_render::IRect {
    let bounds = crate::effects::image_grid::layer_rect(v.p);
    if bounds.is_empty() { roi } else { bounds }
}

/// The sphere is drawn whole, also where it is past the layer's edges.
fn sphere_bounds(v: crate::params::Params<'_>, input: bae_render::IRect) -> bae_render::IRect {
    let layer = source_bounds(v, input);
    let offset = v.def.params.iter().find(|p| p.id == 7).and_then(|p| {
        v.render_point(
            p,
            [f64::from(layer.x0), f64::from(layer.y0)],
            layer.size().map(f64::from),
        )
    });
    let (Some([x, y]), radius) = (offset, v.f(6) * v.p.scale) else {
        return input;
    };
    bae_render::IRect::new(
        (x - radius).floor() as i32,
        (y - radius).floor() as i32,
        (x + radius).ceil() as i32 + 1,
        (y + radius).ceil() as i32 + 1,
    )
}
