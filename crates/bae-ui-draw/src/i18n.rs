//! The words of this module. Illustrator and After Effects have other Chinese ones for some of the
//! same English (Fill, Group): here Illustrator's hold, elsewhere those that were there.

use std::collections::HashMap;
use std::sync::LazyLock;

use bae_ui::i18n::{Lang, lang};

type Words = &'static [(&'static str, &'static str)];

const ALL: &[Words] = &[
    crate::ZH,
    crate::appearance::ZH,
    crate::blends::ZH,
    crate::brushes::ZH,
    crate::canvas::guides::ZH,
    crate::gradient::ZH,
    bae_ui_panels::gradient::ZH,
    crate::craft::ZH,
    crate::edits::ZH,
    crate::effects::ZH,
    crate::canvas::bucket::ZH,
    crate::envelopes::ZH,
    crate::live_paints::ZH,
    crate::export::ZH,
    crate::find::ZH,
    crate::info::ZH,
    crate::layers::ZH,
    crate::links::ZH,
    crate::styles::ZH,
    crate::symbols::ZH,
    crate::tool_options::ZH,
    crate::trace::ZH,
    crate::live::ZH,
    crate::names::ZH,
    crate::clip::ZH,
    crate::raster::ZH,
    crate::guide::ZH,
    crate::glyph_panel::ZH,
    crate::control::ZH,
    crate::masks::ZH,
    crate::texts::ZH,
    crate::open::ZH,
    crate::package::ZH,
    crate::paint::ZH,
    crate::recolor::ZH,
    crate::repeats::ZH,
    crate::colors::ZH,
    crate::swatches::ZH,
    bae_ui_panels::colors::ZH,
    crate::save::ZH,
    crate::screens::ZH,
    crate::selected::ZH,
];

static OWN: LazyLock<HashMap<&str, &str>> =
    LazyLock::new(|| ALL.iter().copied().flatten().copied().collect());

pub fn tr(en: &str) -> &str {
    match lang() {
        Lang::En => en,
        Lang::Zh => OWN.get(en).copied().unwrap_or_else(|| bae_ui::i18n::tr(en)),
    }
}

/// For what others show: titles of panels, menus and steps to undo.
pub fn register() {
    for word in ALL.iter().copied().flatten() {
        if !bae_ui::i18n::has_translation(word.0) {
            bae_ui::i18n::register(&[*word]);
        }
    }
}
