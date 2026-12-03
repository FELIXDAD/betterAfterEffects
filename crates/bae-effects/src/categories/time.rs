mod time_blend;

use crate::{Registry, effects::temporal};

pub(crate) fn register(registry: &mut Registry) {
    time_blend::register(registry);
    registry.native(temporal::prewarm, temporal::builtins());
}
