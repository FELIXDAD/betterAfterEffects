//! Controls that only show what an effect keeps in its own data: Levels'
//! Input, Gamma and Output (the channel Channel selects) and
//! Hue/Saturation's Hue, Saturation and Lightness (the range Channel Control
//! selects). AE takes the values from the data, whatever the controls'
//! streams hold. BAE draws the selected slot from the controls and the
//! others from the data, until the data is keyframed.

use bae_model::effect::{param_attr, param_id};
use bae_model::{AttrSpec, EffectDef, PrimSpec, Value};
use std::ops::RangeInclusive;

pub(super) struct Controls {
    /// The parameter with the data (BAE: its numbers).
    pub(super) data: u32,
    /// The menu whose choice (from 1) the controls show.
    selector: u32,
    ids: RangeInclusive<u32>,
    /// Where the numbers of each choice start.
    starts: &'static [usize],
    /// The numbers in AE's bytes, as projects of earlier versions keep them.
    read: fn(&[u8]) -> Option<Vec<f64>>,
}

fn levels(data: &[u8]) -> Option<Vec<f64>> {
    let floats = data.get(8..108)?.as_chunks::<4>().0.iter();
    Some(floats.map(|b| f32::from_be_bytes(*b).into()).collect())
}

fn ranges(data: &[u8]) -> Option<Vec<f64>> {
    let words = data.get(..180)?.as_chunks::<4>().0.iter();
    Some(words.map(|b| i32::from_be_bytes(*b).into()).collect())
}

pub(super) fn controls(match_name: &str) -> Option<Controls> {
    Some(match match_name {
        // Five numbers a channel: RGB, red, green, blue, alpha. (The obsolete
        // Levels has the same.)
        "ADBE Easy Levels2" | "ADBE Easy Levels" => Controls {
            data: 2,
            selector: 1,
            ids: 3..=7,
            starts: &[0, 5, 10, 15, 20],
            read: levels,
        },
        // Master's three, then for each range its four points and its three.
        "ADBE HUE SATURATION" => Controls {
            data: 3,
            selector: 2,
            ids: 4..=6,
            starts: &[0, 7, 14, 21, 28, 35, 42],
            read: ranges,
        },
        _ => return None,
    })
}

/// Whether parameter `id` of effect `match_name` shows a value of its data.
pub(super) fn is_shown(match_name: &str, id: u32) -> bool {
    controls(match_name).is_some_and(|c| c.ids.contains(&id))
}

fn attr(spec: &PrimSpec, id: u32) -> Option<&AttrSpec> {
    spec.attrs.get(&param_attr(id))
}

impl Controls {
    /// Where the numbers the controls show start; `default`: the menu's.
    fn start(&self, spec: &PrimSpec, default: f64) -> usize {
        let chosen = attr(spec, self.selector).and_then(|a| a.value.as_ref()?.as_f64());
        let chosen = chosen.unwrap_or(default) as usize;
        self.starts[chosen.clamp(1, self.starts.len()) - 1]
    }

    fn data_keyed(&self, spec: &PrimSpec) -> bool {
        attr(spec, self.data).is_some_and(|a| !a.keyframes.is_empty())
    }
}

/// Sets the controls of an effect read from AE from its data (keyed, as at
/// the first key; the keys are what renders).
pub(super) fn show(match_name: &str, spec: &mut PrimSpec) {
    let Some(c) = controls(match_name) else {
        return;
    };
    let data = attr(spec, c.data).and_then(|a| {
        let key = || a.keyframes.values().next().map(|k| &k.value);
        a.value.as_ref().or_else(key)
    });
    let Some(Value::FloatList(numbers)) = data else {
        return;
    };
    let shown: Vec<f64> = (numbers.iter().skip(c.start(spec, 1.)).copied())
        .take(c.ids.clone().count())
        .collect();
    for (id, v) in c.ids.zip(shown) {
        let value = AttrSpec::with_value(Value::Float(v));
        spec.attrs.insert(param_attr(id).into(), value);
    }
}

/// An effect's data with what its controls show in it, for AE; `None` where
/// there is nothing to add: all of it is as in a new effect, or the data is
/// keyframed.
pub(super) fn data(match_name: &str, spec: &PrimSpec, def: &EffectDef) -> Option<AttrSpec> {
    let c = controls(match_name)?;
    if c.data_keyed(spec) {
        return None;
    }
    let default = |id: u32| def.param(id)?.default.as_ref();
    let kept = attr(spec, c.data).and_then(|a| a.value.as_ref());
    let new = default(c.data);
    let mut numbers = match kept.or(new)? {
        Value::FloatList(n) => n.clone(),
        Value::Bytes(b) => (c.read)(b)?,
        _ => return None,
    };
    let start = c.start(
        spec,
        default(c.selector).and_then(Value::as_f64).unwrap_or(1.),
    );
    for (at, id) in (start..).zip(c.ids) {
        let own = attr(spec, id).and_then(|a| a.value.as_ref()?.as_f64());
        *numbers.get_mut(at)? = own.or_else(|| default(id)?.as_f64())?;
    }
    let value = Value::FloatList(numbers);
    (kept.is_some() || new != Some(&value)).then(|| AttrSpec::with_value(value))
}

/// Whether attribute `name` is a control AE cannot have the value of: it has
/// keyframes or an expression, which AE has for the data only.
pub(super) fn animated(match_name: &str, spec: &PrimSpec, name: &str) -> bool {
    let Some(c) = controls(match_name).filter(|c| !c.data_keyed(spec)) else {
        return false;
    };
    param_id(name).is_some_and(|id| c.ids.contains(&id))
        && (spec.attrs.get(name)).is_some_and(|a| !a.keyframes.is_empty() || a.expression.is_some())
}
