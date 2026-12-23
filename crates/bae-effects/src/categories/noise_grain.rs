pub(crate) mod fractal;
pub(crate) use fractal::LATTICE;
pub(crate) mod grain;
use crate::Registry;

use super::packages;

pub(crate) fn register(registry: &mut Registry) {
    registry.native(grain::prewarm, grain::builtins());
    registry.native(fractal::prewarm, fractal::builtins());
    packages(
        registry,
        &[
            embedded!(
                "add-grain",
                ["shaders/add_grain.wgsl", "shaders/field.wgsl"]
            ),
            embedded!(
                "noise-variants",
                [
                    "shaders/noise_alpha.wgsl",
                    "shaders/hls.wgsl",
                    "shaders/noise_hls.wgsl",
                    "shaders/noise_hls_auto.wgsl"
                ]
            ),
            embedded!("noise", ["shaders/noise.wgsl"]),
            embedded!(
                "rank-filters",
                [
                    "shaders/dust_scratches.wgsl",
                    "shaders/rank.wgsl",
                    "shaders/median.wgsl",
                ]
            ),
        ],
    )
}
