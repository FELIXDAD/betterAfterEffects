pub(crate) mod cc;
mod elastic;
mod rolling;
mod warp;

use crate::{Registry, effects};

pub(crate) fn register(registry: &mut Registry) {
    cc::register(registry);
    registry.native(warp::prewarm, [warp::builtin()]);
    registry.native(rolling::prewarm, [rolling::builtin()]);
    registry.native(elastic::prewarm, [elastic::smear(), elastic::reshape()]);
    registry.native(effects::distort::prewarm, effects::distort::builtins());
    registry.native(
        effects::distort::warps::prewarm,
        effects::distort::warps::entries(),
    );
    registry.native(
        effects::compound::prewarm,
        [effects::compound::displacement()],
    );
    registry.native(effects::liquify::prewarm, [effects::liquify::liquify()]);
    registry.native(effects::puppet::prewarm, [effects::puppet::puppet_effect()]);
}
