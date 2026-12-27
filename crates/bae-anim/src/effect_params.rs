//! Effect parameter names for expressions: `effect("Gaussian Blur")("Blurriness")`.
//! The model stores parameters by id (`param:0001`); their names live in the
//! effect definitions, which other crates own: the app registers an
//! [`EffectParams`] once (bae-ui-motion's effect registries).

use std::sync::{Arc, RwLock};

use bae_model::{AttrSpec, PrimView, Time, Value, layer_styles};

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
    /// The sliders of effect `match_name` AE shows as their value's share of
    /// their valid range, in percent (Fill's Opacity is 0 to 1, Drop Shadow's
    /// 0 to 255), by id with that range: expressions read and give the
    /// percentage (AE 26.2.1).
    fn shares(&self, match_name: &str) -> Vec<(u32, [f64; 2])> {
        let _ = match_name;
        Vec::new()
    }
    /// The least and the greatest value of a parameter that has them
    /// ([`bae_model::ParamKind::range`]): what lies between its keyframes and
    /// what an expression gives are brought into this range.
    fn range(&self, match_name: &str, id: u32) -> Option<[f64; 2]> {
        let _ = (match_name, id);
        None
    }
    /// The app learns pseudo effect `match_name` from the definition an instance of it carries
    /// ([`bae_model::effect::DEFINITION_ATTR`]), and answers for it from then on.
    fn define(&self, match_name: &str, definition: &str) {
        let _ = (match_name, definition);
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

/// Makes the pseudo effect `effect` known to the app, if it is one and new: a project or a preset
/// brings its definition along. Whoever evaluates it asks here first, with or without a window.
pub fn meet_effect(effect: &PrimView<'_>) {
    let word = |attr: &str| effect.value(attr).and_then(Value::as_str);
    if let Some(name) = word(crate::schema::effect::MATCH_NAME)
        && bae_model::effect::is_pseudo(name)
        && let Some(defs) = effect_params()
        && defs.count(name).is_none()
        && let Some(definition) = word(bae_model::effect::DEFINITION_ATTR)
    {
        defs.define(name, definition);
    }
}

/// How expressions see a slider of [`EffectParams::shares`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Share {
    min: f64,
    max: f64,
}

impl Share {
    pub(crate) fn new([min, max]: [f64; 2]) -> Self {
        Share { min, max }
    }

    /// `v` as its percentage.
    pub(crate) fn shown(self, v: Value) -> Value {
        self.map(v, |v| (v - self.min) * 100.0 / (self.max - self.min))
    }

    /// The value a percentage stands for.
    pub(crate) fn value(self, shown: Value) -> Value {
        self.map(shown, |v| self.min + v * (self.max - self.min) / 100.0)
    }

    pub(crate) fn speed(self, speed: f64) -> f64 {
        speed * 100.0 / (self.max - self.min)
    }

    fn map(self, v: Value, f: impl Fn(f64) -> f64) -> Value {
        match v {
            Value::Float(v) => Value::Float(f(v)),
            Value::Int(v) => Value::Float(f(v as f64)),
            v => v,
        }
    }
}

/// The effect `view`'s match name, and which of its parameters `attr` is.
fn parameter<'a>(view: &PrimView<'a>, attr: &str) -> Option<(&'a str, u32)> {
    let id = attr.strip_prefix(crate::schema::effect::PARAM_PREFIX)?;
    let name = view.value(crate::schema::effect::MATCH_NAME)?.as_str()?;
    Some((name, id.parse().ok()?))
}

/// The range AE keeps the values of `attr` of `view` in, wherever they come
/// from between keyframes or from an expression (`None`: any number).
pub fn value_range(view: &PrimView<'_>, attr: &str) -> Option<(f64, f64)> {
    use crate::schema::layer;
    if let Some((name, id)) = parameter(view, attr) {
        let [min, max] = match name {
            layer_styles::RENDER_ID => layer_styles::range(id),
            _ => effect_params()?.range(name, id),
        }?;
        return (min <= max).then_some((min, max));
    }
    let range = crate::schema::range(view.prim_type(), attr)?;
    Some(match attr {
        // A range in characters, words or lines instead of percent.
        "start" | "end" | "offset"
            if view.value("units").and_then(Value::as_str) == Some("index") =>
        {
            (-99_999.0, 99_999.0)
        }
        layer::TIME_REMAP => (
            range.0,
            crate::eval::source_end(view).map_or(range.1, Time::as_seconds),
        ),
        _ => range,
    })
}

/// How expressions see parameter `attr` of the effect `view`, if as a share.
pub(crate) fn share(view: &PrimView<'_>, attr: &str) -> Option<Share> {
    let (name, id) = parameter(view, attr)?;
    let shares = effect_params()?.shares(name);
    let (_, range) = shares.into_iter().find(|(i, _)| *i == id)?;
    Some(Share::new(range))
}

/// The keyframes of `attr` of `view` as a curve (`None`: there are none), in
/// its [`value_range`] and with what only the effect's definition tells
/// ([`EffectParams::counts`]).
pub fn curve_of(view: &PrimView<'_>, attr: &str, spec: &AttrSpec) -> Option<Curve> {
    let curve = Curve::new(&spec.keyframes, crate::schema::curve_kind(attr, spec))?;
    Some(as_told(view, attr, curve))
}

fn as_told(view: &PrimView<'_>, attr: &str, mut curve: Curve) -> Curve {
    if counts(view, attr) {
        curve = curve.counting();
    }
    match value_range(view, attr) {
        Some((min, max)) => curve.with_clamp(min, max),
        None => curve,
    }
}

/// What [`curve_of`] is at `t`, for who asks once a frame ([`Curve::around`]).
pub fn keyed_value(view: &PrimView<'_>, attr: &str, spec: &AttrSpec, t: Time) -> Option<Value> {
    let kind = crate::schema::curve_kind(attr, spec);
    let curve = Curve::around(&spec.keyframes, kind, t)?;
    Some(as_told(view, attr, curve).sample(t))
}

/// Whether `attr` is a slider of whole numbers of the effect `view`.
pub(crate) fn counts(view: &PrimView<'_>, attr: &str) -> bool {
    parameter(view, attr)
        .is_some_and(|(name, id)| effect_params().is_some_and(|params| params.counts(name, id)))
}
