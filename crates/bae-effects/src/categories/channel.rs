mod filters;
mod set_matte;
use super::packages;
use crate::Registry;
use crate::effects;

pub(crate) fn register(registry: &mut Registry) {
    registry.native(filters::prewarm, filters::entries());
    packages(
        registry,
        &[
            embedded!(
                "channel-composite",
                [
                    "shaders/remove_color_matting.wgsl",
                    "shaders/solid_composite.wgsl"
                ]
            ),
            embedded!("invert", ["shaders/invert.wgsl"]),
            embedded!("shift-channels", ["shaders/shift_channels.wgsl"]),
        ],
    );
    registry.native(set_matte::prewarm, [set_matte::builtin()]);
    registry.native(
        effects::morphology::prewarm,
        [effects::morphology::minimax()],
    );
}
