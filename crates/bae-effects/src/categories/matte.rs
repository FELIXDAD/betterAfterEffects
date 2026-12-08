use super::keying::keyer;
use crate::Registry;
use crate::effects;

mod definition;
pub(crate) mod fill;
mod roto;

pub(crate) fn register(registry: &mut Registry) {
    registry.native(roto::prewarm, [roto::builtin()]);
    registry.prewarm.push(fill::prewarm);
    registry.native(keyer::prewarm, [keyer::builtin(keyer::Kind::Soft)]);
    registry.native(keyer::prewarm, [keyer::builtin(keyer::Kind::Hard)]);
    registry.native(
        effects::morphology::prewarm,
        [effects::morphology::simple_choker()],
    );
    registry.native(
        effects::spatial::prewarm,
        [effects::spatial::choker::builtin()],
    );
}
