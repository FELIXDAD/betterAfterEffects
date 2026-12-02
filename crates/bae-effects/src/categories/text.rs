mod glyphs;
mod legacy;
use crate::Registry;

pub(crate) fn register(registry: &mut Registry) {
    registry.native(glyphs::prewarm, [glyphs::numbers(), glyphs::timecode()]);
    legacy::register(registry);
}
