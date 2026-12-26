mod cc;
mod filters;
mod smoothie;
use super::packages;
use crate::Registry;
use crate::effects::spatial;

pub(crate) fn register(registry: &mut Registry) {
    cc::register(registry);
    registry.native(filters::prewarm, filters::entries());
    // (They stand in for plug-ins' effects and are none of the built-in ones.)
    registry.native(crate::effects::deep_glow::prewarm, []);
    registry.native(crate::effects::long_shadow::prewarm, []);
    registry.native(
        crate::effects::compound::prewarm,
        [crate::effects::compound::texturize()],
    );
    packages(
        registry,
        &[
            embedded!("find-edges", ["shaders/find_edges.wgsl"]),
            embedded!("posterize", ["shaders/posterize.wgsl"]),
            embedded!(
                "threshold",
                [
                    "shaders/threshold.wgsl",
                    "shaders/threshold_math.wgsl",
                    "shaders/cc_threshold.wgsl",
                    "shaders/cc_threshold_rgb.wgsl"
                ]
            ),
            embedded!(
                "stylize-brush",
                ["shaders/scatter.wgsl", "shaders/brush_strokes.wgsl"]
            ),
            embedded!("strobe", ["shaders/strobe.wgsl"]),
        ],
    );
    registry.native(spatial::prewarm, spatial::definitions::stylize());
    registry.native(spatial::prewarm, spatial::stylize::stylize_builtins());
}
