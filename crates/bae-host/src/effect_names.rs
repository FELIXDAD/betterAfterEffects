//! What an effect is called in the UI language, as in After Effects.

use std::sync::OnceLock;

use bae_catalog::AeEffect;
use bae_effects::registries::{chinese, global};
use bae_model::{EffectDef, PrimPath, Stage};
use bae_motion::query;

static DIRECTORY: OnceLock<fn() -> &'static [AeEffect]> = OnceLock::new();

/// Where After Effects' own names of its effects are, when BAE is in the program.
pub fn set_directory(all: fn() -> &'static [AeEffect]) {
    let _ = DIRECTORY.set(all);
}

/// Every AE 26 effect of the Effect menu (299 in 22 categories); nothing where BAE is not in the
/// program.
pub fn directory() -> &'static [AeEffect] {
    DIRECTORY.get().map_or(&[], |all| all())
}

/// Localized effect name of `match_name` (AE directory, then the definition).
pub fn effect_name(match_name: &str, def: Option<&EffectDef>) -> String {
    if let Some(e) = directory().iter().find(|e| e.match_name == match_name) {
        return if chinese() { e.name_zh } else { e.name }.to_owned();
    }
    let Some(def) = def else {
        return match_name.to_owned();
    };
    if chinese()
        && !bae_i18n::has_translation(&def.name)
        && let Some(info) = global().and_then(|r| r.info(match_name))
    {
        return info.name_zh.clone();
    }
    bae_i18n::tr(&def.name).to_owned()
}

/// The name an applied effect shows: its own, or — while it still has the
/// effect's English default name ("Gaussian Blur", "Gaussian Blur 2") — the
/// effect's name in the UI language (AE names effects in the language they
/// were applied in; BAE stores the English one).
pub fn instance_name(stage: &Stage, effect: &PrimPath) -> String {
    let name = query::display_name_of(stage, effect);
    let match_name = stage
        .prim(effect)
        .and_then(|v| query::static_value(&v, "match_name"))
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    let def = global().and_then(|r| r.def(&match_name));
    let english = directory()
        .iter()
        .find(|e| e.match_name == match_name)
        .map(|e| e.name.to_owned())
        .or_else(|| def.as_ref().map(|d| d.name.clone()));
    let Some(english) = english else {
        return name;
    };
    let shown = effect_name(&match_name, def.as_deref());
    if name == english {
        return shown;
    }
    match name
        .strip_prefix(english.as_str())
        .and_then(|r| r.strip_prefix(' '))
    {
        Some(n) if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => format!("{shown} {n}"),
        _ => name,
    }
}
