//! Effects as panels know them: their definitions, and what is dragged onto a layer or a clip.

use std::sync::{Arc, RwLock};

use bae_app::{Registry, Resources};
use bae_effects::EffectInfo;
use bae_model::{EffectDef, PrimPath, Stage};
use bae_motion::effect::{effects_of, layer_of_effect};
use bae_render::effect::registry_id;

use crate::presets::{Parts, PresetSource};

mod ae_effect;
pub mod manager;
mod names;

pub use ae_effect::AeEffect;
pub use names::*;

/// Puts the effect `match_name` on what is selected.
pub const APPLY: &str = "motion.effect.apply";

/// The category an effect is listed under: a plug-in may name none.
pub fn listed_category(category: &str) -> &str {
    if category.trim().is_empty() {
        "Uncategorized"
    } else {
        category
    }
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
/// resources at hand (property labels in a timeline).
static GLOBAL: RwLock<Option<EffectRegistries>> = RwLock::new(None);

/// Makes `registries` the process's.
pub fn set_global(registries: EffectRegistries) {
    *GLOBAL.write().unwrap() = Some(registries);
}

/// The process's registries.
pub fn global() -> Option<EffectRegistries> {
    GLOBAL.read().unwrap().clone()
}

/// The effect registries of `resources`, or the process's.
pub fn registries(resources: &Resources) -> Option<EffectRegistries> {
    resources.get::<EffectRegistries>().cloned().or_else(global)
}

/// The app's definition of `match_name` (the process's registries), for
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
) -> impl Fn(&str) -> Option<EffectDef> + Send + 'static {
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

/// What an entry of the Effects panel is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// An effect, by its match name.
    Effect(String),
    /// A transition between two clips, by its match name.
    Transition(String),
    Preset(PresetSource),
}

impl What {
    /// What is dragged when it is; a preset's file is read for it.
    pub fn drag(&self) -> EffectDrag {
        match self {
            What::Effect(name) => EffectDrag::Effect(name.clone()),
            What::Transition(name) => EffectDrag::Transition(name.clone()),
            What::Preset(source) => EffectDrag::Preset(source.clone(), source.parts()),
        }
    }
}

/// An effect, transition or animation preset dragged out of the Effects panel onto a layer or a
/// clip (in the timeline or the picture) or into Effect Controls; or effects that are on one,
/// dragged from Effect Controls or the timeline.
#[derive(Clone, Debug)]
pub enum EffectDrag {
    Effect(String),
    Transition(String),
    Preset(PresetSource, Parts),
    /// Effect instances, in stack order: reordered within what they are on, copied
    /// onto another.
    Existing(Arc<[PrimPath]>),
}

impl EffectDrag {
    /// What dragging `effect` takes: the `selected` effects of what it is on when it is one of
    /// them, in stack order, else just it.
    pub fn of(stage: &Stage, selected: &[PrimPath], effect: &PrimPath) -> Self {
        let effects: Vec<PrimPath> = match layer_of_effect(effect) {
            Some(on) if selected.contains(effect) => effects_of(stage, &on)
                .into_iter()
                .filter(|e| selected.contains(e))
                .collect(),
            _ => vec![effect.clone()],
        };
        EffectDrag::Existing(effects.into())
    }

    /// The effects it moves when it is dropped on `on`, which has them already.
    pub fn moved_within(&self, on: &PrimPath) -> Option<&[PrimPath]> {
        match self {
            EffectDrag::Existing(effects)
                if effects
                    .iter()
                    .all(|e| layer_of_effect(e).as_ref() == Some(on)) =>
            {
                Some(effects)
            }
            _ => None,
        }
    }
}

/// `effect.reorder`'s index for dropping `moved` before `target` (`None`:
/// after the last): among the other effects of `on`.
pub fn reorder_index(
    stage: &Stage,
    on: &PrimPath,
    moved: &[PrimPath],
    target: Option<&PrimPath>,
) -> usize {
    let rest: Vec<PrimPath> = effects_of(stage, on)
        .into_iter()
        .filter(|e| !moved.contains(e))
        .collect();
    target
        .and_then(|t| rest.iter().position(|e| e == t))
        .unwrap_or(rest.len())
}
