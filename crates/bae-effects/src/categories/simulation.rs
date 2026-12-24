use crate::Registry;
mod particles;
pub use particles::things_asked;
pub(crate) use particles::{Engine, glue};
use particles::{Kind, builtin, prewarm};

pub(crate) fn register(registry: &mut Registry) {
    registry.native(
        prewarm,
        [
            Kind::World,
            Kind::Systems,
            Kind::Classic,
            Kind::ClassicLe,
            Kind::Rain,
            Kind::Snow,
            Kind::Bubbles,
            Kind::Drizzle,
            Kind::Stars,
            Kind::Scatter,
            Kind::Polly,
            Kind::Shatter,
            Kind::Cards,
            Kind::Playground,
            Kind::Ball,
            Kind::Mercury,
            Kind::Hair,
            Kind::Foam,
            Kind::Wave,
            Kind::Caustics,
        ]
        .map(builtin),
    );
}

pub use particles::projection::{particle_world_projection, particle_world_scene_projection};
