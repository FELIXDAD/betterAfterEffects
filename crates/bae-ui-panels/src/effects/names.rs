//! What effects and their parameters are called, in the language of the program, and which
//! controls an effect has now.

use std::sync::OnceLock;

use bae_model::{EffectDef, EffectParamDef, ParamKind, PrimPath, PrimType, Stage, Value};
use bae_motion::query;
use bae_ui::i18n::{self, Lang};

use super::{AeEffect, global};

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

/// Whether AE's Chinese UI shows `en` as is: effects whose Chinese name is
/// the English one (CC effects, Keylight, Mocha AE …).
pub fn same_in_chinese(en: &str) -> bool {
    directory().iter().any(|e| e.name == en && e.name_zh == en)
}

/// The parameters AE lists for `def`, in its order: `effect("X")(n)` is the
/// n-th (group ends count, AE 26.2.1). BAE's own helpers have no place:
/// a built-in effect's hidden parameters without an AE matchName (the
/// Input Stage menu beside each layer parameter, the values Lumetri Color's
/// custom controls edit). A plugin's parameters all count.
pub fn ae_params(def: &EffectDef) -> impl Iterator<Item = &EffectParamDef> {
    def.params
        .iter()
        .filter(|p| def.plugin.is_some() || p.match_name.is_some() || !p.flags.hidden)
}

/// AE's 1-based position of parameter `id` of `def` (`None`: a helper AE
/// does not list, or no such parameter).
pub fn param_position(def: &EffectDef, id: u32) -> Option<usize> {
    ae_params(def).position(|p| p.id == id).map(|i| i + 1)
}

/// Whether the UI shows Chinese.
pub fn chinese() -> bool {
    i18n::lang() == Lang::Zh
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
        && !i18n::has_translation(&def.name)
        && let Some(info) = global().and_then(|r| r.info(match_name))
    {
        return info.name_zh.clone();
    }
    i18n::tr(&def.name).to_owned()
}

/// Whether AE marks `match_name` as GPU accelerated (the badge after the fx
/// switch in Effect Controls): AE's published flag for its own effects, the
/// definition's for plugin effects.
pub fn gpu_accelerated(match_name: &str, def: Option<&EffectDef>) -> bool {
    match directory().iter().find(|e| e.match_name == match_name) {
        Some(e) => e.capabilities & 8 != 0,
        None => def.is_some_and(|d| d.gpu),
    }
}

/// Whether AE marks the effect with its warning triangle: it works in fewer
/// bits per channel than the project (an 8-bpc effect in a 16 or 32 bpc
/// project; the depths AE lists for its own effects).
pub fn below_project_depth(stage: &Stage, match_name: &str) -> bool {
    let bit = match bae_motion::project_settings::bit_depth(stage) {
        8 => return false,
        32 => 4,
        _ => 2,
    };
    directory()
        .iter()
        .find(|e| e.match_name == match_name)
        .is_some_and(|e| e.capabilities & bit == 0)
}

/// Whether the applied effect `effect` has no definition: its plug-in is not
/// loaded (AE shows it as missing). Not one BAE leaves out on purpose.
pub fn is_missing(stage: &Stage, effect: &PrimPath) -> bool {
    let Some(match_name) = stage
        .prim(effect)
        .and_then(|p| query::static_value(&p, "match_name"))
    else {
        return false;
    };
    let Some(match_name) = match_name.as_str() else {
        return false;
    };
    bae_model::effect::left_out(match_name).is_none()
        && global().is_some_and(|r| r.def(match_name).is_none())
}

/// The name Effect Controls and the Timeline show: [`instance_name`], after
/// AE's "Missing: " when the effect's plug-in is not loaded.
pub fn shown_name(stage: &Stage, effect: &PrimPath) -> String {
    let name = instance_name(stage, effect);
    if is_missing(stage, effect) {
        format!("{}{name}", i18n::tr("Missing: "))
    } else {
        name
    }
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

/// Localized label of `param` of effect `match_name`.
pub fn param_label(match_name: &str, param: &EffectParamDef) -> String {
    if chinese()
        && let Some(info) = global().and_then(|r| r.info(match_name))
        && let Some((_, zh)) = info.param_names_zh.iter().find(|(id, _)| *id == param.id)
    {
        return zh.clone();
    }
    i18n::tr(&param.name).to_owned()
}

/// Localized label of parameter `id` of the effect at `effect` (the
/// timeline's property names); `None` when the effect is unknown.
pub fn param_label_of(match_name: &str, id: u32) -> Option<String> {
    let def = global()?.def(match_name)?;
    let param = def.param(id)?;
    Some(param_label(match_name, param))
}

/// Localized popup options of `param` of effect `match_name`.
pub fn option_labels(match_name: &str, param: &EffectParamDef) -> Vec<String> {
    let ParamKind::Popup { options } = &param.kind else {
        return Vec::new();
    };
    if chinese()
        && let Some(info) = global().and_then(|r| r.info(match_name))
        && let Some((_, zh)) = info.param_options_zh.iter().find(|(id, _)| *id == param.id)
        && zh.len() == options.len()
    {
        return zh.clone();
    }
    options.iter().map(|o| i18n::tr(o).to_owned()).collect()
}

/// The items of the popup `param` of the effect `prim`: a Dropdown Menu
/// Control's own (`menu_items`, a JSON list written by scripts'
/// setPropertyParameters and the .aep reader), else the definition's.
pub fn popup_items(
    stage: &Stage,
    effect: &PrimPath,
    def: &EffectDef,
    param: &EffectParamDef,
) -> Vec<String> {
    if def.match_name == "ADBE Dropdown Control"
        && param.id == 1
        && let Some(items) = stage
            .prim(effect)
            .and_then(|p| query::static_value(&p, "menu_items"))
        && let Some(items) = items.as_str().and_then(|s| serde_json::from_str(s).ok())
    {
        return items;
    }
    option_labels(&def.match_name, param)
}

/// Large plug-ins can rename over a thousand controls in one operation.
/// The timeline and Effect Controls share one parse per document revision.
pub fn instance_controls(
    stage: &Stage,
    effect: &PrimPath,
) -> Option<std::rc::Rc<bae_aex::effect::dialog::ParamControls>> {
    use bae_aex::effect::dialog::{self, ParamControls};
    use std::{cell::RefCell, collections::HashMap, rc::Rc};
    let prim = stage.prim(effect)?;
    prim.attr(bae_model::effect::AEX_CONTROLS_ATTR)?;
    #[derive(Default)]
    struct Cache {
        revision: u64,
        entries: HashMap<PrimPath, Rc<ParamControls>>,
    }
    thread_local! {
        static CACHE: RefCell<Cache> = RefCell::default();
    }
    Some(CACHE.with_borrow_mut(|cache| {
        if cache.revision != stage.revision() {
            cache.entries.clear();
            cache.revision = stage.revision();
        }
        cache
            .entries
            .entry(effect.clone())
            .or_insert_with(|| Rc::new(dialog::controls(stage, effect)))
            .clone()
    }))
}

/// The items of `attr` when it is a popup of the effect `effect` (the
/// Timeline's dropdown).
pub fn popup_of(stage: &Stage, effect: &PrimPath, attr: &str) -> Option<Vec<String>> {
    let match_name = query::static_value(&stage.prim(effect)?, "match_name")?;
    let def = global()?.def(match_name.as_str()?)?;
    let param = def.param(bae_model::effect::param_id(attr)?)?;
    if let Some(items) =
        instance_controls(stage, effect).and_then(|c| c.get(&param.id)?.choices.clone())
    {
        return Some(items);
    }
    matches!(param.kind, ParamKind::Popup { .. }).then(|| popup_items(stage, effect, &def, param))
}

/// The match name and definition of the parameter `attr` of the effect
/// `effect` (`None` for other attributes and prims).
pub fn param_of(stage: &Stage, effect: &PrimPath, attr: &str) -> Option<(String, EffectParamDef)> {
    let match_name = query::static_value(&stage.prim(effect)?, "match_name")?;
    let match_name = match_name.as_str()?.to_owned();
    let def = global()?.def(&match_name)?;
    let param = def.param(bae_model::effect::param_id(attr)?)?.clone();
    Some((match_name, param))
}

/// A slider's range in Effect Controls: the instance's own (Edit Value…),
/// else the definition's. `None` for other parameters.
pub fn slider_range(stage: &Stage, effect: &PrimPath, param: &EffectParamDef) -> Option<[f64; 2]> {
    let ParamKind::Slider {
        slider_min,
        slider_max,
        ..
    } = param.kind
    else {
        return None;
    };
    let own = stage
        .prim(effect)
        .and_then(|p| query::static_value(&p, &bae_motion::effect::slider_range_attr(param.id)));
    Some(match own {
        Some(Value::Vec2(range)) => range,
        _ => [slider_min, slider_max],
    })
}

/// The layer an effect instance belongs to.
pub fn layer_of(effect: &PrimPath) -> Option<PrimPath> {
    bae_motion::effect::layer_of_effect(effect)
}

/// Masks of the layer `effect` is on, Mask 1 first (AE's mask popups).
pub fn layer_masks(stage: &Stage, effect: &PrimPath) -> Vec<PrimPath> {
    let Some(masks) = layer_of(effect).and_then(|l| l.child("masks").ok()) else {
        return Vec::new();
    };
    stage
        .children(&masks)
        .into_iter()
        .filter(|m| stage.prim(m).is_some_and(|v| v.is_a(&PrimType::MASK)))
        .collect()
}
