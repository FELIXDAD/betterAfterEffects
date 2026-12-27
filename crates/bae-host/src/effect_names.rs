//! What an effect is called in the UI language, as in After Effects.

use bae_effects::registries::{chinese, global};
use bae_model::EffectDef;

/// Localized effect name of `match_name` (AE directory, then the definition).
pub fn effect_name(match_name: &str, def: Option<&EffectDef>) -> String {
    if let Some(e) = bae_catalog::ae_effects()
        .iter()
        .find(|e| e.match_name == match_name)
    {
        return if chinese() { e.name_zh } else { e.name }.to_owned();
    }
    match def {
        Some(d) => bae_i18n::tr(&d.name).to_owned(),
        None => match_name.to_owned(),
    }
}

/// The name an applied effect shows: its own, or — while it still has the
/// effect's English default name ("Gaussian Blur", "Gaussian Blur 2") — the
/// effect's name in the UI language (AE names effects in the language they
/// were applied in; BAE stores the English one).
pub fn instance_name(stage: &bae_model::Stage, effect: &bae_model::PrimPath) -> String {
    let name = bae_motion::query::display_name_of(stage, effect);
    let match_name = stage
        .prim(effect)
        .and_then(|v| bae_motion::query::static_value(&v, "match_name"))
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    let def = global().and_then(|r| r.def(&match_name));
    let english = bae_catalog::ae_effects()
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
