//! An entry of After Effects' Effect menu. `bae-ui-motion`'s `build.rs` includes this file: no
//! dependencies beyond `std`.

/// One AE effect of the Effect menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AeEffect {
    /// AE category (English).
    pub category: &'static str,
    /// AE matchName (the effect's document identity).
    pub match_name: &'static str,
    /// English name.
    pub name: &'static str,
    /// Name in AE's Chinese UI.
    pub name_zh: &'static str,
    /// GPU and channel depths as After Effects' Effects & Presets panel
    /// filters them (see `effects.tsv` in `bae-ui-motion`).
    pub capabilities: u8,
}
