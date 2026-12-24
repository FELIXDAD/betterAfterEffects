pub(crate) mod aliases;
mod profiles;
use crate::{Registry, effects};
pub(crate) fn register(registry: &mut Registry) {
    super::packages(
        registry,
        &[embedded!(
            "utility",
            [
                "shaders/cc_overbrights.wgsl",
                "shaders/hdr_compander.wgsl",
                "shaders/hdr_highlight_compression.wgsl"
            ]
        )],
    );
    registry.effects.extend(aliases::entries());
    registry.native(
        aliases::prewarm,
        [aliases::grow_bounds(), aliases::cineon_converter()],
    );
    registry.effects.push(effects::lut::builtin());
}
