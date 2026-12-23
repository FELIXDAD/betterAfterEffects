//! Effect parameter names for expressions: `effect("Gaussian Blur")("Blurriness")`.
//! The model stores parameters by id (`param:0001`); their names live in the
//! effect definitions, which other crates own: the app registers an
//! [`EffectParams`] once (bae-ui-motion's effect registries).

use std::sync::{Arc, RwLock};

use bae_model::{AttrSpec, PrimView};

use crate::curve::Curve;

/// What expressions ask about an effect's parameters.
pub trait EffectParams: Send + Sync {
    /// The id of the parameter of effect `match_name` that `name` names: its
    /// English or localized name, or its own match name.
    fn id(&self, match_name: &str, name: &str) -> Option<u32>;
    /// The parameter's AE name (English).
    fn name(&self, match_name: &str, id: u32) -> Option<String>;
    /// How many parameters AE lists for the effect (`None`: an effect the
    /// app does not know). BAE's own helper parameters (a layer
    /// parameter's Input Stage menu) are not among them.
    fn count(&self, match_name: &str) -> Option<usize>;
    /// The id of the parameter AE numbers `index` (1-based, in Effect
    /// Controls order with group ends counted: `effect("Fractal Noise")(24)`
    /// is Evolution, id 23). `None`: an unknown effect or no such position.
    fn id_at(&self, match_name: &str, index: usize) -> Option<u32>;
    /// The position AE gives parameter `id` ([`Self::id_at`]'s inverse):
    /// `thisProperty.propertyIndex`, and what the pick whip writes.
    fn position(&self, match_name: &str, id: u32) -> Option<usize>;
    /// The defaults of effect `match_name`'s parameters that are the same on
    /// any layer, by id: what a parameter an instance does not store reads
    /// as (the model leaves defaults out; AE has a value for every
    /// parameter). Empty for an effect the app does not know.
    fn defaults(&self, match_name: &str) -> Vec<(u32, bae_model::Value)> {
        let _ = match_name;
        Vec::new()
    }
    /// Whether the parameter is a slider of whole numbers: it passes through
    /// them from key to key, where a menu's choice waits for the next key.
    fn counts(&self, match_name: &str, id: u32) -> bool {
        let _ = (match_name, id);
        false
    }
    /// Whether a plug-in renders the effect: it gets what it keeps besides the
    /// parameters ([`bae_model::effect::STATE_ATTR`]) with them.
    fn is_plugin(&self, match_name: &str) -> bool {
        let _ = match_name;
        false
    }
}

static PARAMS: RwLock<Option<Arc<dyn EffectParams>>> = RwLock::new(None);

/// Registers where parameter names come from (once, at startup).
pub fn set_effect_params(params: Arc<dyn EffectParams>) {
    *PARAMS.write().unwrap() = Some(params);
}

pub(crate) fn effect_params() -> Option<Arc<dyn EffectParams>> {
    PARAMS.read().unwrap().clone()
}

/// The keyframes of `attr` of `view` as a curve (`None`: there are none), with
/// what only the effect's definition tells ([`EffectParams::counts`]).
pub fn curve_of(view: &PrimView<'_>, attr: &str, spec: &AttrSpec) -> Option<Curve> {
    let curve = Curve::new(&spec.keyframes, crate::schema::curve_kind(attr, spec))?;
    Some(if counts(view, attr) {
        curve.counting()
    } else {
        curve
    })
}

/// Whether `attr` is a slider of whole numbers of the effect `view`.
pub(crate) fn counts(view: &PrimView<'_>, attr: &str) -> bool {
    let id = attr.strip_prefix(crate::schema::effect::PARAM_PREFIX);
    let Some(id) = id.and_then(|id| id.parse().ok()) else {
        return false;
    };
    let name = view.value(crate::schema::effect::MATCH_NAME);
    name.and_then(|name| name.as_str())
        .is_some_and(|name| effect_params().is_some_and(|params| params.counts(name, id)))
}
