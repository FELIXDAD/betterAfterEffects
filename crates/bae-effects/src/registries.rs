//! The effects an app has, for everything that asks for one by its AE matchName: panels,
//! scripts, reading and writing AE projects, and expressions, which name an effect's
//! parameters (`effect("Gaussian Blur")("Blurriness")`).
//!
//! [`crate::EffectsModule`] publishes them: a program with the effects has all of this,
//! whatever else it is made of.

use std::sync::{Arc, OnceLock, RwLock};

use bae_app::{Owner, Registry, Resources};
use bae_model::{EffectDef, EffectParamDef, ParamKind};
use bae_render::effect::registry_id;

use crate::catalog::EffectInfo;

/// The app's effect registries (definitions and catalog entries), as an app
/// resource for panels, menus and scripts.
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
        let known = self.defs.get(&registry_id(match_name));
        known.or_else(|| clip_only(match_name))
    }

    /// The catalog entry of `match_name` (built-in effects).
    pub fn info(&self, match_name: &str) -> Option<Arc<EffectInfo>> {
        let known = self.infos.get(&registry_id(match_name));
        known.or_else(|| Some(own(match_name)?.1.clone()))
    }
}

/// The definition of an effect only clips have ([`crate::premiere::own`]). One of them is known
/// wherever its project is opened, but no list of effects for layers has it, so it is not in the
/// registries.
pub fn clip_only(match_name: &str) -> Option<Arc<EffectDef>> {
    Some(own(match_name)?.0.clone())
}

fn own(match_name: &str) -> Option<&'static (Arc<EffectDef>, Arc<EffectInfo>)> {
    static OWN: OnceLock<Vec<(Arc<EffectDef>, Arc<EffectInfo>)>> = OnceLock::new();
    let own = OWN.get_or_init(|| {
        let own = crate::premiere::own().iter();
        own.map(|e| (Arc::new(e.def().clone()), Arc::new(e.info.clone())))
            .collect()
    });
    own.iter().find(|(_, info)| info.match_name == match_name)
}

/// The registries every panel sees; also kept process-wide for code without
/// resources at hand (property labels in the timeline).
static GLOBAL: RwLock<Option<EffectRegistries>> = RwLock::new(None);

/// Makes `registries` the process-wide ones, which expressions name effects' parameters by.
pub fn publish(registries: EffectRegistries) {
    put(&mut GLOBAL.write().unwrap(), registries);
}

/// [`publish`] unless there are some: those of the process's app, not of another one made
/// beside it (tests, which take effects out of theirs).
pub(crate) fn publish_first(registries: EffectRegistries) {
    let mut global = GLOBAL.write().unwrap();
    if global.is_none() {
        put(&mut global, registries);
    }
}

/// The owner of the definitions [`define_pseudo`] registers.
const PSEUDO: &str = "project-pseudo-effects";

/// Registers pseudo effect `match_name` by the `definition` an instance of it carries (AE's
/// controls defined in XML, `Pseudo/…`, Dropdown Menu Controls among them), unless it is known.
pub fn define_pseudo(defs: &Registry<EffectDef>, match_name: &str, definition: &str) {
    let id = registry_id(match_name);
    if !bae_model::effect::is_pseudo(match_name) || defs.contains(&id) {
        return;
    }
    let def = serde_json::from_str::<EffectDef>(definition).ok();
    if let Some(def) = def.filter(|def| def.match_name == match_name) {
        let _ = defs.register(Owner::module(PSEUDO), id.into_owned(), def);
    }
}

fn put(global: &mut Option<EffectRegistries>, registries: EffectRegistries) {
    bae_anim::set_effect_params(Arc::new(ParamNames(registries.clone())));
    *global = Some(registries);
}

/// Parameter names for expressions (`effect("Gaussian Blur")("Blurriness")`,
/// `("模糊度")` as zh AE writes it) from the effect definitions.
pub struct ParamNames(pub EffectRegistries);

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
            .or_else(|| named(&|p| bae_i18n::translation(&p.name) == Some(name)))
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

    fn define(&self, match_name: &str, definition: &str) {
        define_pseudo(&self.0.defs, match_name, definition);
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

/// The effect registries of `resources`, or the process-wide ones.
pub fn registries(resources: &Resources) -> Option<EffectRegistries> {
    resources.get::<EffectRegistries>().cloned().or_else(global)
}

/// The process-wide registries.
pub fn global() -> Option<EffectRegistries> {
    GLOBAL.read().unwrap().clone()
}

/// The app's definition of `match_name` (the process-wide registries), for
/// code without resources at hand (reading presets on a worker).
pub fn definition(match_name: &str) -> Option<Arc<EffectDef>> {
    global()?.def(match_name)
}

/// BAE's effect definitions by AE matchName, for reading an AE project off
/// the UI thread, and for writing one. Resolve a missing name from the
/// installed AE plug-ins before deciding whether to keep a placeholder, or
/// that its parameters cannot be written: they may not have been read yet.
pub fn ae_effect_lookup(
    resources: &Resources,
) -> impl Fn(&str) -> Option<bae_model::effect::EffectDef> + Send + 'static {
    let effects = registries(resources);
    let pending = resources.get::<bae_app::PendingRegistrations>().cloned();
    let pending = pending.or_else(bae_app::PendingRegistrations::published);
    move |name| {
        let effects = effects.as_ref()?;
        let def = effects.def(name).or_else(|| {
            let known = bae_model::effect::registered_name(name);
            pending.as_ref()?.resolve(known);
            effects.def(name)
        })?;
        Some((*def).clone())
    }
}

/// Whether the UI shows Chinese.
pub fn chinese() -> bool {
    bae_i18n::lang() == bae_i18n::Lang::Zh
}

/// Localized label of `param` of effect `match_name`.
pub fn param_label(match_name: &str, param: &EffectParamDef) -> String {
    if chinese()
        && let Some(info) = global().and_then(|r| r.info(match_name))
        && let Some((_, zh)) = info.param_names_zh.iter().find(|(id, _)| *id == param.id)
    {
        return zh.clone();
    }
    bae_i18n::tr(&param.name).to_owned()
}

/// Localized label of parameter `id` of the effect at `effect` (the
/// timeline's property names); `None` when the effect is unknown.
pub fn param_label_of(match_name: &str, id: u32) -> Option<String> {
    let def = global()?.def(match_name)?;
    let param = def.param(id)?;
    Some(param_label(match_name, param))
}
