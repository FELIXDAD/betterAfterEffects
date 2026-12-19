mod expression;
mod preset;
use crate::Registry;
pub(crate) use expression::Control;

pub(crate) fn register(registry: &mut Registry) {
    registry.effects.extend(expression::builtins());
    registry.effects.extend(preset::builtins());
}
