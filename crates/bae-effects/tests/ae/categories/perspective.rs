use super::{ORIGINAL, Suite, USAGE_1};

pub(super) const SUITE: Suite = Suite {
    default_cases: &[ORIGINAL],
    golden_only: &[USAGE_1],
    ..Suite::EMPTY
};
