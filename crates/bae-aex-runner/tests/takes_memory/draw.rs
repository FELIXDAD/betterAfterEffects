//! Frames of BAE's own test plug-in without a composition.

use std::sync::Arc;

use bae_gpu::GpuContext;
use bae_render::effect::registry_id;
use bae_render::{EffectParams, GpuImage, IRect, testing};

use crate::takes_memory::Installed;

/// A frame of it on a small layer: the picture, which is the layer's.
pub fn draw(installed: &Installed, gpu: &Arc<GpuContext>, params: &EffectParams<'_>) -> GpuImage {
    let effects = &installed.registries.effects;
    let effect = effects.get(&registry_id("BAE Takes Memory")).unwrap();
    let rect = IRect::new(0, 0, 64, 64);
    let pixels = vec![[0.2, 0.4, 0.6, 1.0]; 64 * 64];
    let input = testing::upload(gpu, rect, 1.0, &pixels).unwrap();
    let out = testing::render_effect(gpu, &*effect, params, &input, rect).unwrap();
    let pixel = testing::read_pixels(gpu, &out).unwrap()[0];
    assert!((pixel[0] - 0.2).abs() < 1e-2, "{pixel:?}");
    out
}
