pub(crate) mod keyer;
use super::packages;
use crate::Registry;
mod cleanup;
mod inner_outer;
mod spill;

pub(crate) fn register(registry: &mut Registry) {
    registry.native(keyer::prewarm, [keyer::builtin(keyer::Kind::Keylight)]);
    registry.native(keyer::prewarm, [keyer::builtin(keyer::Kind::Cleaner)]);
    registry.native(cleanup::prewarm, cleanup::builtins());
    registry.native(spill::prewarm, [spill::builtin()]);
    registry.native(inner_outer::prewarm, [inner_outer::builtin()]);
    packages(
        registry,
        &[embedded!(
            "keying",
            [
                "shaders/color_difference_key.wgsl",
                "shaders/color_range.wgsl",
                "shaders/extract.wgsl",
                "shaders/unmult.wgsl",
                "shaders/linear_color_key.wgsl",
                "shaders/spill_suppressor.wgsl",
            ]
        )],
    );
}
