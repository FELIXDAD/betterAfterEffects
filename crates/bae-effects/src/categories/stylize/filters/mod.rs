//! Layer-space GPU filters and their AE parameter mappings.
mod definitions;
use crate::effects::sampled::{Bumped, Sampled, Shader, unchanged};
use crate::{Builtin, gpu, rust_builtin};
use bae_gpu::wgpu;
use bae_render::RenderError;
pub(crate) use definitions::entries;
use std::sync::Arc;
static CC_KALEIDA: Shader = Shader {
    label: "bae.effects/cc_kaleida",
    source: &[
        bae_gpu::wgsl!("../../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("../../../shaders/layer_sampling.wgsl"),
        bae_gpu::wgsl!("cc_kaleida.wgsl"),
    ],
};
static CC_REPETILE: Shader = Shader {
    label: "bae.effects/cc_repetile",
    source: &[
        bae_gpu::wgsl!("../../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("../../../shaders/layer_sampling.wgsl"),
        bae_gpu::wgsl!("cc_repetile.wgsl"),
    ],
};
static CC_GLASS: Shader = Shader {
    label: "bae.effects/cc_glass",
    source: &[
        bae_gpu::wgsl!("../../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("../../../shaders/layer_sampling.wgsl"),
        bae_gpu::wgsl!("../../../effects/surface_lights.wgsl"),
        bae_gpu::wgsl!("../../../effects/smeared.wgsl"),
        bae_gpu::wgsl!("cc_glass.wgsl"),
    ],
};

pub(crate) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    for shader in [&CC_KALEIDA, &CC_REPETILE, &CC_GLASS] {
        shader.kernel(rt, format)?;
    }
    Ok(())
}
fn repeat_bounds(v: crate::params::Params<'_>, r: bae_render::IRect) -> bae_render::IRect {
    if r.is_empty() {
        return r;
    }
    let expand = |id| (v.f(id) * v.p.scale).ceil() as i32;
    bae_render::IRect::new(
        r.x0 - expand(2),
        r.y0 - expand(4),
        r.x1 + expand(1),
        r.y1 + expand(3),
    )
}

fn source_bounds(v: crate::params::Params<'_>, roi: bae_render::IRect) -> bae_render::IRect {
    let bounds = crate::effects::image_grid::layer_rect(v.p);
    if bounds.is_empty() { roi } else { bounds }
}

fn repeat_input(v: crate::params::Params<'_>, roi: bae_render::IRect) -> bae_render::IRect {
    let bounds = source_bounds(v, roi);
    // Where nothing is repeated the layer is itself, but two kinds read other pixels
    // of it there too: those that turn tiles, which are squares (`turned` in
    // cc_repetile.wgsl), and borders that blend with what lies beyond them.
    let elsewhere = matches!(v.popup(5), 6..=10 | 12..=15) || v.f(6) > 0.0;
    if bounds.contains(&roi) && !elsewhere {
        roi
    } else {
        bounds
    }
}

fn glass_input(v: crate::params::Params<'_>, roi: bae_render::IRect) -> bae_render::IRect {
    // What is moved past the right or the lower edge folds back: twice as far as it is
    // moved from there, and two pixels (`smeared`).
    let most = v.f(6).abs() * v.f(5).abs() * 0.02;
    roi.inflate((most * v.p.scale).ceil() as i32 + 2)
}
