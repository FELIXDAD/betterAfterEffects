use crate::Registry;
use crate::effects;

mod definition;
pub(crate) mod fill;
pub(crate) mod refine;
mod roto;

pub(crate) fn register(registry: &mut Registry) {
    registry.native(roto::prewarm, [roto::builtin()]);
    registry.prewarm.push(fill::prewarm);
    registry.native(refine::prewarm, [refine::builtin(refine::Kind::Soft)]);
    registry.native(refine::prewarm, [refine::builtin(refine::Kind::Hard)]);
    registry.native(
        effects::morphology::prewarm,
        [effects::morphology::simple_choker()],
    );
    registry.native(
        effects::spatial::prewarm,
        [effects::spatial::choker::builtin()],
    );
}
