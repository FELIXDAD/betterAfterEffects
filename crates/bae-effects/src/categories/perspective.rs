mod basic_3d;
mod camera_tracker;
mod cc;
mod filters;
mod glasses;
mod stereo;
mod track_points;
use super::packages;
use crate::Registry;
use crate::effects::spatial;

pub(crate) fn register(registry: &mut Registry) {
    cc::register(registry);
    basic_3d::register(registry);
    registry.native(glasses::prewarm, [glasses::builtin()]);
    registry.effects.push(stereo::builtin());
    registry.native(track_points::prewarm, [camera_tracker::entry()]);
    registry.native(filters::prewarm, filters::entries());
    packages(
        registry,
        &[
            embedded!("bevel-edges", ["shaders/bevel_edges.wgsl"]),
            embedded!("bevel-alpha", ["shaders/bevel_alpha.wgsl"]),
        ],
    );
    registry.native(spatial::prewarm, [spatial::definitions::perspective()]);
    registry.native(
        spatial::prewarm,
        [spatial::stylize::radial_shadow_builtin()],
    );
}
