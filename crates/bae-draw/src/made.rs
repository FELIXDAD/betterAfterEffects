//! Groups that are drawn with more than what is in them: BAI makes it of that each time.

use bae_model::PrimView;

use crate::blend::Blend;
use crate::repeat::Repeat;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Made {
    Blend(Blend),
    Repeat(Repeat),
}

impl Made {
    /// `None`: it is a group as any other, or something of an .ai file that is only shown.
    pub fn of(group: &PrimView<'_>) -> Option<Self> {
        let blend = Blend::of(group).map(Made::Blend);
        blend.or_else(|| Repeat::of(group).map(Made::Repeat))
    }
}
