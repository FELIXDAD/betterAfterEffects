//! Groups that are drawn with more than what is in them: BAI makes it of that each time.

use bae_model::PrimView;

use crate::blend::Blend;
use crate::envelope::Envelope;
use crate::repeat::Repeat;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Made {
    Blend(Blend),
    Repeat(Repeat),
    Envelope(Envelope),
}

impl Made {
    /// `None`: it is a group as any other, or something of an .ai file that is only shown.
    pub fn of(group: &PrimView<'_>) -> Option<Self> {
        let blend = Blend::of(group).map(Made::Blend);
        let repeat = || Repeat::of(group).map(Made::Repeat);
        let envelope = || Envelope::of(group).map(Made::Envelope);
        blend.or_else(repeat).or_else(envelope)
    }
}
