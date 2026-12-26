//! Effects in the motion workspace: the AE effect directory behind the Effect
//! menu and the Effects & Presets panel, applying effects (menu, double-click,
//! drag and drop onto layers), and the Effect Controls panel content.
//!
//! Every AE effect is listed in AE's categories; effects BAE does not
//! implement (no definition in the app's `Registry<EffectDef>`) are greyed,
//! like AE shows unavailable items. Applying runs `effect.apply` (bae-motion).

pub(crate) mod browser;
mod colorama_ui;
pub(crate) mod controls;
mod curves_ui;
mod eq_response;
mod exr;
mod greyed;
mod hue_range_ui;
mod levels_ui;
mod lumetri_curve;
mod lumetri_ui;
pub(crate) mod lut;
pub mod manager;
mod pinyin;
pub(crate) mod plugin_ui;
pub(crate) mod pseudo;
pub(crate) mod renumber;
mod warp_grid;

pub(crate) use plugin_ui::color_picker as plugin_color_picker;

use std::sync::{Arc, RwLock};

use bae_app::{Registry, Resources};
use bae_effects::EffectInfo;
use bae_model::{EffectDef, EffectParamDef, ParamKind, PrimPath, PrimType, Stage};
use bae_render::effect::registry_id;
use bae_ui::i18n::{self, Lang};
use bae_ui::menu::{MenuItemSpec, MenuPos};
use bae_ui::{ActionHandler, Invocation, PanelContext};
use serde_json::json;

use crate::common;
use crate::session::SharedSession;
use crate::why;

/// Action: apply the effect `{"match_name": …}` to the selected layers.
pub const APPLY: &str = "motion.effect.apply";
/// Action: Effect ▸ Last Effect (apply the last applied effect again).
pub const LAST_EFFECT: &str = "motion.effect.last_effect";
/// Action: Apply Recently Used Animation Preset (AE: Cmd+Opt+Shift+F, the
/// newest of Animation ▸ Recent Animation Presets).
pub const LAST_PRESET: &str = "motion.anim.recent_animation_preset";
/// Action: Effect ▸ Remove All (every effect of the selected layers).
pub const REMOVE_ALL: &str = "motion.effect.remove_all";

pub use crate::catalog::AeEffect;

/// Every AE 26 effect of the Effect menu (299 in 22 categories; from the
/// command catalog).
pub fn directory() -> &'static [AeEffect] {
    crate::catalog::ae_effects()
}

/// Whether AE's Chinese UI shows `en` as is: effects whose Chinese name is
/// the English one (CC effects, Keylight, Mocha AE …).
pub fn same_in_chinese(en: &str) -> bool {
    directory().iter().any(|e| e.name == en && e.name_zh == en)
}

/// The Chinese names of AE's effects, for the menu and the panels
/// (`bae_ui::i18n`; categories come with the menu table). Existing UI terms
/// are not overridden.
pub(crate) fn register_i18n() {
    let pairs: Vec<(&'static str, &'static str)> = directory()
        .iter()
        .filter(|e| !i18n::has_translation(e.name))
        .map(|e| (e.name, e.name_zh))
        .collect();
    i18n::register(&pairs);
    i18n::register(&[(
        "Click to add a point. Drag to adjust. Shift-drag vertically. Ctrl/Cmd-click to remove.",
        "单击添加控制点，拖动调整。按住 Shift 垂直拖动，按住 Ctrl 或 Command 单击移除。",
    )]);
}

/// The app's effect registries (definitions and catalog entries), as an app
/// resource for the panels and menus.
#[derive(Clone)]
pub struct EffectRegistries {
    /// Parameter definitions (built-in and plugin effects).
    pub defs: Arc<Registry<EffectDef>>,
    /// Catalog entries of built-in effects (Chinese names, keywords).
    pub infos: Arc<Registry<EffectInfo>>,
}

impl std::fmt::Debug for EffectRegistries {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EffectRegistries").finish_non_exhaustive()
    }
}

impl EffectRegistries {
    /// The definition of `match_name`.
    pub fn def(&self, match_name: &str) -> Option<Arc<EffectDef>> {
        self.defs.get(&registry_id(match_name))
    }

    /// The catalog entry of `match_name` (built-in effects).
    pub fn info(&self, match_name: &str) -> Option<Arc<EffectInfo>> {
        self.infos.get(&registry_id(match_name))
    }
}

/// The registries every panel sees; also kept process-wide for code without
/// resources at hand (property labels in the timeline).
static GLOBAL: RwLock<Option<EffectRegistries>> = RwLock::new(None);

pub(crate) fn set_global(registries: EffectRegistries) {
    bae_anim::set_effect_params(Arc::new(ParamNames(registries.clone())));
    *GLOBAL.write().unwrap() = Some(registries);
}

/// Parameter names for expressions (`effect("Gaussian Blur")("Blurriness")`,
/// `("模糊度")` as zh AE writes it) from the effect definitions.
struct ParamNames(EffectRegistries);

impl bae_anim::EffectParams for ParamNames {
    fn id(&self, match_name: &str, name: &str) -> Option<u32> {
        let def = self.0.def(match_name)?;
        let named = |is: &dyn Fn(&EffectParamDef) -> bool| def.params.iter().find(|p| is(p));
        // The effect's own Chinese names first: the shared translations have
        // not all of them ("Contrast" is missing there).
        let info = self.0.info(match_name);
        let zh = |id: u32| {
            let names = info.as_ref().map_or(&[][..], |i| &i.param_names_zh);
            names.iter().any(|(i, zh)| *i == id && zh == name)
        };
        named(&|p| p.name == name || p.match_name.as_deref() == Some(name))
            .or_else(|| named(&|p| zh(p.id)))
            .or_else(|| named(&|p| i18n::translation(&p.name) == Some(name)))
            .map(|p| p.id)
    }

    fn name(&self, match_name: &str, id: u32) -> Option<String> {
        let def = self.0.def(match_name)?;
        def.param(id).map(|p| p.name.clone())
    }

    fn count(&self, match_name: &str) -> Option<usize> {
        Some(ae_params(&*self.0.def(match_name)?).count())
    }

    fn id_at(&self, match_name: &str, index: usize) -> Option<u32> {
        let def = self.0.def(match_name)?;
        ae_params(&def).nth(index.checked_sub(1)?).map(|p| p.id)
    }

    fn position(&self, match_name: &str, id: u32) -> Option<usize> {
        param_position(&*self.0.def(match_name)?, id)
    }

    fn defaults(&self, match_name: &str) -> Vec<(u32, bae_model::Value)> {
        let Some(def) = self.0.def(match_name) else {
            return Vec::new();
        };
        // A point whose default is a fraction of the layer is not the same
        // on every layer.
        def.params
            .iter()
            .filter(|p| {
                p.flags.point_default_space() == bae_model::effect::PointDefaultSpace::Pixels
            })
            .filter_map(|p| Some((p.id, p.default.clone()?)))
            .collect()
    }

    fn counts(&self, match_name: &str, id: u32) -> bool {
        let def = self.0.def(match_name);
        let kind = def.as_ref().and_then(|def| Some(&def.param(id)?.kind));
        matches!(kind, Some(ParamKind::Slider { integer: true, .. }))
    }

    fn shares(&self, match_name: &str) -> Vec<(u32, [f64; 2])> {
        let Some(def) = self.0.def(match_name) else {
            return Vec::new();
        };
        let range = |p: &EffectParamDef| match &p.kind {
            ParamKind::Slider {
                valid_min,
                valid_max,
                display,
                ..
            } if display == "fraction" => Some([*valid_min, *valid_max]),
            _ => None,
        };
        // Those of 0 to 100 are percentages as they are.
        def.params
            .iter()
            .filter_map(|p| Some((p.id, range(p)?)))
            .filter(|(_, r)| r[1] > r[0] && *r != [0.0, 100.0])
            .collect()
    }

    fn range(&self, match_name: &str, id: u32) -> Option<[f64; 2]> {
        self.0.def(match_name)?.param(id)?.kind.range()
    }

    fn is_plugin(&self, match_name: &str) -> bool {
        // (BAE's own CC Particle World reads the Opacity Map there.)
        let def = self.0.def(match_name);
        def.is_some_and(|def| def.plugin.is_some() || match_name == "CC Particle World")
    }
}

/// The parameters AE lists for `def`, in its order: `effect("X")(n)` is the
/// n-th (group ends count, AE 26.2.1). BAE's own helpers have no place:
/// a built-in effect's hidden parameters without an AE matchName (the
/// Input Stage menu beside each layer parameter, the values Lumetri Color's
/// custom controls edit). A plugin's parameters all count.
pub(crate) fn ae_params(def: &EffectDef) -> impl Iterator<Item = &EffectParamDef> {
    def.params
        .iter()
        .filter(|p| def.plugin.is_some() || p.match_name.is_some() || !p.flags.hidden)
}

/// AE's 1-based position of parameter `id` of `def` (`None`: a helper AE
/// does not list, or no such parameter).
pub(crate) fn param_position(def: &EffectDef, id: u32) -> Option<usize> {
    ae_params(def).position(|p| p.id == id).map(|i| i + 1)
}

/// The effect registries of `resources`, or the process-wide ones.
pub(crate) fn registries(resources: &Resources) -> Option<EffectRegistries> {
    resources.get::<EffectRegistries>().cloned().or_else(global)
}

fn global() -> Option<EffectRegistries> {
    GLOBAL.read().unwrap().clone()
}

/// The app's definition of `match_name` (the process-wide registries), for
/// code without resources at hand (reading presets on a worker).
pub(crate) fn definition(match_name: &str) -> Option<Arc<EffectDef>> {
    global()?.def(match_name)
}

/// Whether the UI shows Chinese.
fn chinese() -> bool {
    i18n::lang() == Lang::Zh
}

/// Localized effect name of `match_name` (AE directory, then the definition).
pub(crate) fn effect_name(match_name: &str, def: Option<&EffectDef>) -> String {
    if let Some(e) = directory().iter().find(|e| e.match_name == match_name) {
        return if chinese() { e.name_zh } else { e.name }.to_owned();
    }
    match def {
        Some(d) => i18n::tr(&d.name).to_owned(),
        None => match_name.to_owned(),
    }
}

/// Whether AE marks `match_name` as GPU accelerated (the badge after the fx
/// switch in Effect Controls): AE's published flag for its own effects, the
/// definition's for plugin effects.
pub(crate) fn gpu_accelerated(match_name: &str, def: Option<&EffectDef>) -> bool {
    match directory().iter().find(|e| e.match_name == match_name) {
        Some(e) => e.capabilities & 8 != 0,
        None => def.is_some_and(|d| d.gpu),
    }
}

/// Whether AE marks the effect with its warning triangle: it works in fewer
/// bits per channel than the project (an 8-bpc effect in a 16 or 32 bpc
/// project; the depths AE lists for its own effects).
pub(crate) fn below_project_depth(stage: &bae_model::Stage, match_name: &str) -> bool {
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

/// Brings to the front the Effect Controls that shows `layer`: one locked to
/// it, else one following the selection; when every one is locked to another
/// layer, a new one beside them (AE: Effect Controls is a viewer, and a locked
/// viewer opens another for a new layer).
pub(crate) fn open_controls(cx: &mut PanelContext<'_>, layer: &PrimPath) {
    let views = common::session(cx.resources).lock().controls_views.clone();
    let id = views
        .iter()
        .find(|(_, locked)| locked.as_ref() == Some(layer))
        .or_else(|| views.iter().find(|(_, locked)| locked.is_none()))
        .map(|(id, _)| id.clone())
        .unwrap_or_else(|| {
            if views.is_empty() {
                "effect_controls".to_owned()
            } else {
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_micros();
                format!("effect_controls:layer-{stamp}")
            }
        });
    cx.invoke_with(bae_ui::action::ids::OPEN_PANEL, json!({ "id": id }));
}

/// Whether the applied effect `effect` has no definition: its plug-in is not
/// loaded (AE shows it as missing). Not one BAE leaves out on purpose.
pub(crate) fn is_missing(stage: &bae_model::Stage, effect: &bae_model::PrimPath) -> bool {
    let Some(match_name) = stage
        .prim(effect)
        .and_then(|p| bae_motion::query::static_value(&p, "match_name"))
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
pub(crate) fn shown_name(stage: &bae_model::Stage, effect: &bae_model::PrimPath) -> String {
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
pub(crate) fn instance_name(stage: &bae_model::Stage, effect: &bae_model::PrimPath) -> String {
    let name = bae_motion::query::display_name_of(stage, effect);
    let match_name = stage
        .prim(effect)
        .and_then(|v| bae_motion::query::static_value(&v, "match_name"))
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
pub(crate) fn param_label(match_name: &str, param: &EffectParamDef) -> String {
    if chinese()
        && let Some(info) = global().and_then(|r| r.info(match_name))
        && let Some((_, zh)) = info.param_names_zh.iter().find(|(id, _)| *id == param.id)
    {
        return zh.clone();
    }
    i18n::tr(&param.name).to_owned()
}

/// The edits (`attr.set_many`) that follow the user's since revision `before`
/// ([`bae_aex::effect::dialog::before`]), as in AE: a color picked for an effect
/// BAE draws sets the sliders it stands for ([`bae_effects::picked_sliders`]).
/// `now`: the time of an effect's composition.
pub fn picked_colors(
    stage: &bae_model::Stage,
    before: u64,
    now: &dyn Fn(&bae_model::PrimPath) -> bae_model::Time,
) -> Vec<serde_json::Value> {
    let events = stage.changes_since(before).into_iter().flatten();
    let mut edits = Vec::new();
    for change in events.flat_map(|event| &event.changes) {
        let bae_model::Change::AttrChanged { path, attr, .. } = change else {
            continue;
        };
        let sliders = || {
            let id = bae_model::effect::param_id(attr)?;
            let name = stage.prim(path)?.value("match_name")?.as_str()?.to_owned();
            bae_effects::picked_sliders(&name, id, [0.0; 4])?;
            if bae_aex::effect::dialog::renders(&name) {
                return None;
            }
            let eval = &mut bae_anim::Evaluator::new();
            let picked = crate::common::current_value(eval, stage, path, attr, now(path))?;
            let bae_model::Value::Color(picked) = picked else {
                return None;
            };
            bae_effects::picked_sliders(&name, id, picked)
        };
        let Some(sliders) = sliders() else {
            continue;
        };
        let time = bae_motion::query::to_key_time(stage, path, now(path));
        edits.extend(sliders.map(|(id, v)| {
            let attr = bae_model::effect::param_attr(id);
            serde_json::json!({"path": path, "attr": attr, "time": time, "value": bae_model::Value::Float(v)})
        }));
    }
    edits
}

/// Localized label of parameter `id` of the effect at `effect` (the
/// timeline's property names); `None` when the effect is unknown.
pub fn param_label_of(match_name: &str, id: u32) -> Option<String> {
    let def = global()?.def(match_name)?;
    let param = def.param(id)?;
    Some(param_label(match_name, param))
}

/// Localized popup options of `param` of effect `match_name`.
pub(crate) fn option_labels(match_name: &str, param: &EffectParamDef) -> Vec<String> {
    let bae_model::effect::ParamKind::Popup { options } = &param.kind else {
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
pub(crate) fn popup_items(
    stage: &Stage,
    effect: &PrimPath,
    def: &EffectDef,
    param: &EffectParamDef,
) -> Vec<String> {
    if def.match_name == "ADBE Dropdown Control"
        && param.id == 1
        && let Some(items) = stage
            .prim(effect)
            .and_then(|p| bae_motion::query::static_value(&p, "menu_items"))
        && let Some(items) = items.as_str().and_then(|s| serde_json::from_str(s).ok())
    {
        return items;
    }
    option_labels(&def.match_name, param)
}

/// Large plug-ins can rename over a thousand controls in one operation.
/// The timeline and Effect Controls share one parse per document revision.
pub(crate) fn instance_controls(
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
pub(crate) fn popup_of(stage: &Stage, effect: &PrimPath, attr: &str) -> Option<Vec<String>> {
    let match_name = bae_motion::query::static_value(&stage.prim(effect)?, "match_name")?;
    let def = global()?.def(match_name.as_str()?)?;
    let param = def.param(bae_model::effect::param_id(attr)?)?;
    if let Some(items) =
        instance_controls(stage, effect).and_then(|c| c.get(&param.id)?.choices.clone())
    {
        return Some(items);
    }
    matches!(param.kind, bae_model::effect::ParamKind::Popup { .. })
        .then(|| popup_items(stage, effect, &def, param))
}

/// The match name and definition of the parameter `attr` of the effect
/// `effect` (`None` for other attributes and prims).
pub(crate) fn param_of(
    stage: &Stage,
    effect: &PrimPath,
    attr: &str,
) -> Option<(String, EffectParamDef)> {
    let match_name = bae_motion::query::static_value(&stage.prim(effect)?, "match_name")?;
    let match_name = match_name.as_str()?.to_owned();
    let def = global()?.def(&match_name)?;
    let param = def.param(bae_model::effect::param_id(attr)?)?.clone();
    Some((match_name, param))
}

/// A slider's range in Effect Controls: the instance's own (Edit Value…),
/// else the definition's. `None` for other parameters.
pub(crate) fn slider_range(
    stage: &Stage,
    effect: &PrimPath,
    param: &EffectParamDef,
) -> Option<[f64; 2]> {
    let bae_model::effect::ParamKind::Slider {
        slider_min,
        slider_max,
        ..
    } = param.kind
    else {
        return None;
    };
    let own = stage.prim(effect).and_then(|p| {
        bae_motion::query::static_value(&p, &bae_motion::effect::slider_range_attr(param.id))
    });
    Some(match own {
        Some(bae_model::Value::Vec2(range)) => range,
        _ => [slider_min, slider_max],
    })
}

/// The layer an effect instance belongs to.
pub(crate) fn layer_of(effect: &PrimPath) -> Option<PrimPath> {
    bae_motion::effect::layer_of_effect(effect)
}

/// Masks of the layer `effect` is on, Mask 1 first (AE's mask popups).
pub(crate) fn layer_masks(stage: &Stage, effect: &PrimPath) -> Vec<PrimPath> {
    let Some(masks) = layer_of(effect).and_then(|l| l.child("masks").ok()) else {
        return Vec::new();
    };
    stage
        .children(&masks)
        .into_iter()
        .filter(|m| stage.prim(m).is_some_and(|v| v.is_a(&PrimType::MASK)))
        .collect()
}

/// An effect or animation preset dragged from Effects & Presets onto a layer
/// (in the Timeline or the viewer) or into Effect Controls; or effects of a
/// layer dragged from Effect Controls or the Timeline.
#[derive(Clone, Debug)]
pub(crate) enum EffectDrag {
    Effect(String),
    Preset(crate::presets::PresetSource, crate::presets::Parts),
    /// Effect instances, in stack order: reordered within their layer, copied
    /// onto another (AE).
    Existing(std::sync::Arc<[PrimPath]>),
}

impl EffectDrag {
    /// Apply it to `layers` (one undo step); effects dragged off a layer are
    /// copied onto the others, selected there.
    pub(crate) fn apply(&self, cx: &mut PanelContext<'_>, layers: &[PrimPath]) {
        match self {
            EffectDrag::Effect(m) => apply(cx, layers, m),
            EffectDrag::Preset(source, parts) => {
                crate::presets::apply_to_layers(cx, layers, source, parts)
            }
            EffectDrag::Existing(effects) => {
                let own: Vec<PrimPath> = effects
                    .iter()
                    .filter_map(bae_motion::effect::layer_of_effect)
                    .collect();
                let others: Vec<PrimPath> = layers
                    .iter()
                    .filter(|l| !own.contains(l))
                    .cloned()
                    .collect();
                let (targets, refused) = applicable(cx, &others, false);
                if targets.is_empty() {
                    if refused {
                        refuse_lights_and_cameras(cx);
                    }
                    return;
                }
                let trees: Vec<_> = bae_motion::copy_content(cx.stage, effects)
                    .into_iter()
                    .map(|c| c.tree)
                    .collect();
                let before = targets
                    .iter()
                    .flat_map(|l| bae_motion::effect::effects_of(cx.stage, l))
                    .collect();
                common::session(cx.resources)
                    .lock()
                    .expect(crate::session::Pending::NewEffects {
                        layers: targets.clone(),
                        before,
                    });
                cx.invoke_with(
                    "effect.paste",
                    json!({"layers": targets, "effects": trees, "selected": []}),
                );
            }
        }
    }

    /// What dragging `effect` takes: the selected effects of its layer when
    /// it is one of them, else just it.
    pub(crate) fn existing(
        stage: &bae_model::Stage,
        session: &SharedSession,
        effect: &PrimPath,
    ) -> Self {
        let selected = session.lock().selected_effects.clone();
        let effects: Vec<PrimPath> = match bae_motion::effect::layer_of_effect(effect) {
            Some(layer) if selected.contains(effect) => {
                bae_motion::effect::effects_of(stage, &layer)
                    .into_iter()
                    .filter(|e| selected.contains(e))
                    .collect()
            }
            _ => vec![effect.clone()],
        };
        EffectDrag::Existing(effects.into())
    }

    /// Effects of `layer` it reorders when dropped there.
    pub(crate) fn moved_within(&self, layer: &PrimPath) -> Option<&[PrimPath]> {
        match self {
            EffectDrag::Existing(effects)
                if effects
                    .iter()
                    .all(|e| bae_motion::effect::layer_of_effect(e).as_ref() == Some(layer)) =>
            {
                Some(effects)
            }
            _ => None,
        }
    }
}

/// `effect.reorder`'s index for dropping `moved` before `target` (`None`:
/// after the last): among the layer's other effects.
pub(crate) fn reorder_index(
    stage: &bae_model::Stage,
    layer: &PrimPath,
    moved: &[PrimPath],
    target: Option<&PrimPath>,
) -> usize {
    let rest: Vec<PrimPath> = bae_motion::effect::effects_of(stage, layer)
        .into_iter()
        .filter(|e| !moved.contains(e))
        .collect();
    target
        .and_then(|t| rest.iter().position(|e| e == t))
        .unwrap_or(rest.len())
}

/// The layers of `layers` that can take an effect (AE: not lights or
/// cameras; audio layers only audio effects), and whether a light or camera
/// was left out.
fn applicable(cx: &PanelContext<'_>, layers: &[PrimPath], audio: bool) -> (Vec<PrimPath>, bool) {
    let mut refused = false;
    let layers = layers
        .iter()
        .filter(
            |l| match bae_motion::query::layer_kind(cx.stage, l).as_deref() {
                Some("camera" | "light") => {
                    refused = true;
                    false
                }
                Some("audio") => audio,
                _ => true,
            },
        )
        .cloned()
        .collect();
    (layers, refused)
}

/// Whether `match_name` is an audio effect (the only kind audio layers take).
fn is_audio(cx: &PanelContext<'_>, match_name: &str) -> bool {
    registries(cx.resources)
        .and_then(|r| r.def(match_name))
        .is_some_and(|d| d.category == "Audio")
}

/// AE's message when an effect only met lights and cameras.
pub(crate) fn refuse_lights_and_cameras(cx: &PanelContext<'_>) {
    crate::dialogs::alert(
        cx,
        bae_ui::tr("Effect"),
        bae_ui::tr("Effects cannot be applied to lights or cameras.").to_owned(),
    );
}

/// Applies `match_name` to the `layers` that can take it (one undo step) and
/// remembers it for Effect ▸ Last Effect.
pub(crate) fn apply(cx: &mut PanelContext<'_>, layers: &[PrimPath], match_name: &str) {
    let none = layers.is_empty();
    let (layers, refused) = applicable(cx, layers, is_audio(cx, match_name));
    if layers.is_empty() {
        if refused {
            refuse_lights_and_cameras(cx);
        } else {
            let why = if none { why::NO_LAYER } else { why::ONLY_SOUND };
            why::say(cx, APPLY, why);
        }
        return;
    }
    let layers = layers.as_slice();
    // AE selects the layers the effect goes on (a drop's target too) and the
    // applied effect (its point controls show in the viewer).
    let before = layers
        .iter()
        .flat_map(|l| bae_motion::effect::effects_of(cx.stage, l))
        .collect();
    {
        let session = common::session(cx.resources);
        let mut s = session.lock();
        s.selected_layers = layers.to_vec();
        s.expect(crate::session::Pending::NewEffects {
            layers: layers.to_vec(),
            before,
        });
    }
    cx.invoke_with(
        "effect.apply",
        json!({"layers": layers, "match_name": match_name}),
    );
    // AE brings Effect Controls to the front with the new effect.
    if let Some(layer) = layers.first() {
        open_controls(cx, layer);
    }
    common::session(cx.resources).lock().last_effect = Some(match_name.to_owned());
}

/// The selected layers of the active composition.
pub(crate) fn selected_layers(cx: &PanelContext<'_>) -> Vec<PrimPath> {
    let session = common::session(cx.resources);
    if common::active_comp(cx.stage, &session).is_none() {
        return Vec::new();
    }
    let s = session.lock();
    s.selected_layers
        .iter()
        .filter(|l| cx.stage.has_prim(l))
        .cloned()
        .collect()
}

/// Titles of the actions (Keyboard Shortcuts, command palette).
pub(crate) const ACTIONS: &[(&str, &str)] = &[
    (APPLY, "Apply Effect"),
    (LAST_EFFECT, "Last Effect"),
    (LAST_PRESET, "Apply Recently Used Animation Preset"),
    (REMOVE_ALL, "Remove All"),
];

/// Handles the Effect menu's actions.
pub(crate) struct EffectActions;

impl ActionHandler for EffectActions {
    fn actions(&self) -> Vec<String> {
        vec![
            APPLY.into(),
            LAST_EFFECT.into(),
            LAST_PRESET.into(),
            REMOVE_ALL.into(),
            lut::BROWSE.into(),
        ]
    }

    fn workspace(&self) -> Option<&str> {
        Some(crate::menus::WORKSPACE)
    }

    fn handle(&self, inv: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        let layers = selected_layers(cx);
        if !why::can_begin(cx, &common::session(cx.resources), inv) {
            return true;
        }
        match inv.id.as_str() {
            lut::BROWSE => {
                lut::browse(inv, cx);
                true
            }
            APPLY => {
                if let Some(m) = inv.params.get("match_name").and_then(|v| v.as_str()) {
                    apply(cx, &layers, m);
                }
                true
            }
            LAST_EFFECT => {
                let last = common::session(cx.resources).lock().last_effect.clone();
                if let Some(m) = last {
                    apply(cx, &layers, &m);
                }
                true
            }
            LAST_PRESET => {
                let index = inv
                    .params
                    .get("index")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                crate::presets::apply_recent(cx, &layers, index as usize);
                true
            }
            REMOVE_ALL => {
                if !layers.is_empty() {
                    cx.invoke_with("effect.remove_all", json!({"layers": layers}));
                }
                true
            }
            _ => false,
        }
    }
}

/// Whether the selection can take an effect (an active comp with selected
/// layers).
fn has_layers(cx: &bae_ui::menu::MenuContext<'_>) -> bool {
    let session = common::session(cx.resources);
    common::active_comp(cx.stage, &session).is_some() && !session.lock().selected_layers.is_empty()
}

/// Enabled check of Effect ▸ Last Effect.
pub(crate) fn last_effect_enabled(cx: &bae_ui::menu::MenuContext<'_>) -> bool {
    common::session(cx.resources).lock().last_effect.is_some() && has_layers(cx)
}

/// Enabled check of Effect ▸ Remove All: selected layers with effects.
pub(crate) fn remove_all_enabled(cx: &bae_ui::menu::MenuContext<'_>) -> bool {
    has_layers(cx)
        && common::session(cx.resources)
            .lock()
            .selected_layers
            .iter()
            .any(|l| !bae_motion::effect::effects_of(cx.stage, l).is_empty())
}

/// The effect entries of one category submenu of the Effect menu (`path` =
/// `["Effect", <category>]`, `levels` = the submenu's position): every AE
/// effect of the category, sorted by its localized name like AE, greyed
/// unless BAE implements it and layers are selected.
/// How an effect's menu title sorts: as itself in English; in Chinese
/// lowercased with each character as its pinyin, so Chinese names fall among
/// the Latin ones as in AE 26 (场深度 before Cryptomatte, #730).
fn menu_sort_key(title: &str) -> String {
    if bae_ui::i18n::lang() != bae_ui::i18n::Lang::Zh {
        return title.to_owned();
    }
    zh_sort_key(title)
}

/// Effect ▸ Immersive Video in Chinese, top to bottom as AE 26 lists it (read
/// on zh AE 26 for Windows, #731): neither pinyin nor the English order, so it
/// is fixed here. English AE sorts the group alphabetically like every other.
const ZH_IMMERSIVE_VIDEO: [&str; 12] = [
    "VR 球面到平面",
    "VR 分形杂色",
    "VR 锐化",
    "VR 模糊",
    "VR 转换器",
    "VR 降噪",
    "VR 数字故障",
    "VR 色差",
    "VR 平面到球面",
    "VR 发光",
    "VR 旋转球面",
    "VR 颜色渐变",
];

/// [`menu_sort_key`] in Chinese.
fn zh_sort_key(title: &str) -> String {
    if let Some(i) = ZH_IMMERSIVE_VIDEO.iter().position(|n| *n == title) {
        return format!("vr\u{1}{i:02}");
    }
    let mut out = String::with_capacity(title.len() * 2);
    for c in title.chars() {
        match pinyin::PINYIN.binary_search_by_key(&c, |(k, _)| *k) {
            Ok(i) => out.push_str(pinyin::PINYIN[i].1),
            Err(_) => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// Where the Effect menu's category submenus are: the menu's path, the
/// positions of its levels, the position of a category submenu.
type EffectMenu = (Vec<&'static str>, Vec<MenuPos>, MenuPos);
static EFFECT_MENU: std::sync::OnceLock<EffectMenu> = std::sync::OnceLock::new();

/// Records where the Effect menu is (the menu builder does).
pub(crate) fn remember_menu(path: &[&'static str], levels: &[MenuPos], category: MenuPos) {
    let _ = EFFECT_MENU.set((path.to_vec(), levels.to_vec(), category));
}

/// The category an effect is listed under: a plug-in may name none.
fn listed_category(category: &str) -> &str {
    if category.trim().is_empty() {
        "Uncategorized"
    } else {
        category
    }
}

/// Menu ids of plug-in effects.
const PLUGIN_ITEM: &str = "motion.effect.plugin.";

/// Plug-in effects (BAE plug-ins, AE plug-ins) not in AE's directory, in the
/// Effect menu under their category, as AE lists installed plug-ins.
pub(crate) fn publish_plugin_menu(
    defs: &bae_app::Registry<bae_model::EffectDef>,
    menu: &bae_app::Registry<MenuItemSpec>,
    owner: &bae_app::Owner,
    workspace: &str,
) {
    let Some((path, levels, category)) = EFFECT_MENU.get() else {
        return;
    };
    let known: std::collections::HashSet<&str> = directory().iter().map(|e| e.match_name).collect();
    let items: Vec<(String, MenuItemSpec)> = defs
        .snapshot()
        .iter()
        .map(|entry| entry.item().clone())
        .filter(|def| def.plugin.is_some() && !known.contains(def.match_name.as_str()))
        .filter(|def| def.category != bae_model::effect::UNLISTED)
        .map(|def| {
            let mut at = levels.clone();
            at.push(*category);
            at.push(MenuPos::new(1, 0).collated(menu_sort_key));
            let mut submenu: Vec<&str> = path.clone();
            submenu.push(listed_category(&def.category));
            let match_name = def.match_name.clone();
            let check = match_name.clone();
            let spec = MenuItemSpec::new(&submenu, def.name.clone(), APPLY)
                .workspace(workspace)
                .params(json!({"match_name": match_name}))
                .at(at)
                .enabled_when(move |cx| {
                    registries(cx.resources).is_some_and(|r| r.def(&check).is_some())
                        && has_layers(cx)
                });
            let spec = crate::menus::within_reach(spec).beside_its_namesakes();
            (format!("{PLUGIN_ITEM}{}", registry_id(&match_name)), spec)
        })
        .collect();
    let stale: Vec<std::sync::Arc<str>> = menu
        .snapshot()
        .iter()
        .map(|e| e.id().clone())
        .filter(|id| id.starts_with(PLUGIN_ITEM) && !items.iter().any(|(i, _)| **i == **id))
        .collect();
    menu.batch(|tx| {
        for id in stale {
            tx.unregister(&id);
        }
        for (id, spec) in items {
            let _ = tx.replace(owner.clone(), id, std::sync::Arc::new(spec));
        }
    });
}

pub(crate) fn menu_items(
    path: &[&'static str],
    levels: &[MenuPos],
    category: &str,
    workspace: &str,
) -> Vec<(&'static str, MenuItemSpec)> {
    directory()
        .iter()
        .filter(|e| e.category == category)
        .enumerate()
        .map(|(i, e)| {
            let mut at = levels.to_vec();
            at.push(MenuPos::new(0, i as i32 + 1).collated(menu_sort_key));
            let match_name = e.match_name;
            let spec = MenuItemSpec::new(path, e.name, APPLY)
                .workspace(workspace)
                .params(json!({"match_name": match_name}))
                .at(at)
                .enabled_when(move |cx| {
                    registries(cx.resources).is_some_and(|r| r.def(match_name).is_some())
                        && has_layers(cx)
                })
                .edits_project();
            (e.name, spec)
        })
        .collect()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod directory_tests {
    use super::*;

    /// A plug-in effect AE does not list joins the Effect menu under its
    /// category, and leaves it when it is unloaded; AE's own effects and
    /// BAE's built-ins do not get a second entry, one out of use gets none.
    /// Two of one name in one category are both there, as in AE.
    #[test]
    fn plugin_effects_join_the_effect_menu_under_their_category() {
        let _ = crate::menus::items();
        let defs = Registry::<EffectDef>::default();
        let menu = Registry::<MenuItemSpec>::default();
        let owner = bae_app::Owner::plugin("vendor");
        let def = |match_name: &str, category: &str, plugin: bool| EffectDef {
            match_name: match_name.into(),
            name: match_name.trim_end_matches(" for Premiere").into(),
            category: category.into(),
            plugin: plugin.then(|| bae_model::PluginRef {
                id: "vendor".into(),
                version: "1".into(),
            }),
            params: Vec::new(),
            thread_safe: true,
            gpu: false,
        };
        for (m, c, p) in [
            ("Vendor Glow", "Vendor", true),
            ("Vendor Glow for Premiere", "Vendor", true),
            ("Vendor Old", bae_model::effect::UNLISTED, true),
            ("CC Ball Action", "Simulation", true),
            ("Builtin Glow", "Stylize", false),
        ] {
            let id = registry_id(m).into_owned();
            let _ = defs.register(owner.clone(), id, def(m, c, p));
        }
        publish_plugin_menu(&defs, &menu, &owner, "motion");
        let ids: Vec<String> = menu.snapshot().iter().map(|e| e.id().to_string()).collect();
        let id = |name| format!("motion.effect.plugin.{}", registry_id(name));
        let (id, twin) = (id("Vendor Glow"), id("Vendor Glow for Premiere"));
        assert_eq!(ids, [id.clone(), twin]);
        let tree = bae_ui::menu::build_menus_localized(&menu.snapshot(), "motion", &str::to_owned);
        assert!(tree.conflicts.is_empty(), "{:?}", tree.conflicts);
        let spec = menu.get(&id).unwrap();
        assert_eq!(spec.path.last().map(String::as_str), Some("Vendor"));
        assert_eq!(spec.title, "Vendor Glow");
        defs.unregister(&registry_id("Vendor Glow"));
        defs.unregister(&registry_id("Vendor Glow for Premiere"));
        publish_plugin_menu(&defs, &menu, &owner, "motion");
        assert_eq!(menu.snapshot().iter().count(), 0);
    }

    /// #730: Effect ▸ 3D Channel in Chinese sorts as AE 26 (pinyin among the
    /// Latin names).
    #[test]
    fn chinese_effect_menu_sorts_by_pinyin() {
        let mut names = [
            "Cryptomatte",
            "雾 3D",
            "IDentifier",
            "场深度",
            "3D 通道提取",
            "深度遮罩",
            "ID 遮罩",
            "EXtractoR",
        ];
        names.sort_by_key(|n| zh_sort_key(n));
        assert_eq!(
            names,
            [
                "3D 通道提取",
                "场深度",
                "Cryptomatte",
                "EXtractoR",
                "ID 遮罩",
                "IDentifier",
                "深度遮罩",
                "雾 3D",
            ]
        );
    }

    /// #731: Effect ▸ Immersive Video in Chinese keeps AE 26's own order.
    #[test]
    fn chinese_immersive_video_keeps_aes_order() {
        let mut names: Vec<&str> = directory()
            .iter()
            .filter(|e| e.category == "Immersive Video")
            .map(|e| e.name_zh)
            .collect();
        names.sort_by_key(|n| zh_sort_key(n));
        assert_eq!(names, ZH_IMMERSIVE_VIDEO);
    }

    #[test]
    fn gpu_badge_follows_ae_effect_list() {
        assert!(gpu_accelerated("ADBE Gaussian Blur 2", None));
        assert!(!gpu_accelerated("ADBE Gaussian Blur", None));
        assert!(!gpu_accelerated("ADBE Echo", None));
        // Plugin effects: their definition says.
        let mut def = bae_model::EffectDef {
            match_name: "com.example.glow".into(),
            name: "Glow".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: true,
            gpu: true,
        };
        assert!(gpu_accelerated("com.example.glow", Some(&def)));
        def.gpu = false;
        assert!(!gpu_accelerated("com.example.glow", Some(&def)));
    }

    #[test]
    fn directory_matches_ae_menu() {
        let list = directory();
        assert_eq!(list.len(), 299);
        let categories: std::collections::BTreeSet<&str> =
            list.iter().map(|e| e.category).collect();
        let mut want = crate::catalog::effect_categories().to_vec();
        want.sort_unstable();
        assert_eq!(categories.into_iter().collect::<Vec<_>>(), want);
        for m in ["ADBE Gaussian Blur 2", "ADBE Tint", "ADBE Exposure2"] {
            assert!(list.iter().any(|e| e.match_name == m), "{m}");
        }
        assert!(list.iter().all(|e| !e.name_zh.is_empty()));
    }
}

mod zh;
pub(crate) use zh::ZH;

/// Registers this module's Chinese strings and panel (`MotionUiModule::build`).
pub(crate) fn register(app: &mut bae_app::AppBuilder) {
    bae_ui::i18n::register(ZH);
    crate::register_panel(
        app,
        "effects",
        bae_ui::PanelKind::new("Effects & Presets", |spawn| {
            Box::new(browser::EffectsPanel::restore(spawn.state))
        }),
    );
}
