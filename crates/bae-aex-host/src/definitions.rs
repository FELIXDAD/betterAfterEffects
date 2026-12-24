//! What the effects on a comp's layers are, for plug-ins that walk layers' properties:
//! BAE tells a runner of each effect's parameters once, and the effect's number after that.

use std::collections::HashMap;
use std::sync::Arc;

use bae_model::Value;
use bae_model::effect::{EffectDef, EffectParamDef, OWN_LAYER, ParamKind};
use serde::{Deserialize, Serialize};

use crate::ipc::{CompLayer, StreamKind};

/// An effect. Two with one number are the same.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Definition {
    /// Its number, as long as BAE has it.
    pub id: u64,
    /// What it is, in BAE.
    #[serde(skip)]
    pub effect: Option<Arc<EffectDef>>,
    /// Its parameters in order, in the message that tells of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Vec<ParamStream>>,
}

impl Definition {
    /// `effect` as BAE's registry has it.
    pub fn of(effect: Arc<EffectDef>) -> Self {
        Definition {
            id: Arc::as_ptr(&effect) as usize as u64,
            effect: Some(effect),
            params: None,
        }
    }
}

impl PartialEq for Definition {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

/// A parameter of an effect as AE's Dynamic Stream suite has it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ParamStream {
    /// `<the effect's>-0001` …
    pub match_name: String,
    /// Its name in Effect Controls.
    pub name: String,
    /// What its value is; `NoData`: it has none (a group's start or end, a button).
    pub kind: StreamKind,
    /// `percent`, `pixels`, `degrees` or nothing.
    pub units: String,
    /// Not shown.
    pub hidden: bool,
    /// It may have keyframes.
    pub varies: bool,
    /// The least and the most, if it has them.
    pub range: Option<[f64; 2]>,
    /// The number it starts with; `None`: that goes by the layer.
    pub start: Option<[f64; 4]>,
    /// It takes one of a few values.
    pub choice: bool,
}

/// The parameters of `effect`.
pub fn param_streams(effect: &EffectDef) -> Vec<ParamStream> {
    let of = |p: &EffectParamDef| param_stream(&effect.match_name, p);
    effect.params.iter().map(of).collect()
}

fn param_stream(effect: &str, p: &EffectParamDef) -> ParamStream {
    let (kind, units) = match &p.kind {
        ParamKind::Slider { display, .. } => (
            StreamKind::OneD,
            match display.as_str() {
                "percent" | "fraction" => "percent",
                "pixels" => "pixels",
                "degrees" => "degrees",
                _ => "",
            },
        ),
        ParamKind::Angle => (StreamKind::OneD, "degrees"),
        ParamKind::Checkbox | ParamKind::Popup { .. } => (StreamKind::OneD, ""),
        ParamKind::Color => (StreamKind::Color, ""),
        ParamKind::Point => (StreamKind::TwoDSpatial, "pixels"),
        ParamKind::Point3d => (StreamKind::ThreeDSpatial, "pixels"),
        ParamKind::Layer => (StreamKind::Layer, ""),
        ParamKind::Path => (StreamKind::Mask, ""),
        ParamKind::CurvePoints | ParamKind::ArbitraryData => (StreamKind::Data, ""),
        ParamKind::GroupStart
        | ParamKind::GroupEnd
        | ParamKind::Text
        | ParamKind::Button
        | ParamKind::Display => (StreamKind::NoData, ""),
    };
    let still = matches!(
        kind,
        StreamKind::NoData | StreamKind::Layer | StreamKind::Mask
    );
    // (JSON has no infinity.)
    let finite = |r: &[f64; 2]| r.iter().all(|v| v.is_finite());
    let start = match p.default.as_ref().and_then(numbers) {
        _ if matches!(kind, StreamKind::TwoDSpatial | StreamKind::ThreeDSpatial) => None,
        _ if p.flags.default_ref == OWN_LAYER || kind == StreamKind::Mask => None,
        start => Some(start.unwrap_or_default()),
    };
    ParamStream {
        match_name: match &p.match_name {
            Some(name) => name.clone(),
            None => format!("{effect}-{:04}", p.id),
        },
        name: p.name.clone(),
        kind,
        units: units.into(),
        hidden: p.flags.hidden,
        varies: !still && !p.flags.cannot_animate && !p.flags.cannot_time_vary,
        range: p.kind.range().filter(finite),
        start: start.filter(|v| v.iter().all(|v| v.is_finite())),
        choice: matches!(p.kind, ParamKind::Checkbox | ParamKind::Popup { .. }),
    }
}

/// The numbers of `value` as a stream has them (colours alpha first).
pub fn numbers(value: &Value) -> Option<[f64; 4]> {
    Some(match value {
        Value::Float(v) => [*v, 0.0, 0.0, 0.0],
        Value::Int(v) => [*v as f64, 0.0, 0.0, 0.0],
        Value::Bool(v) => [f64::from(u8::from(*v)), 0.0, 0.0, 0.0],
        Value::Vec2([x, y]) => [*x, *y, 0.0, 0.0],
        Value::Vec3([x, y, z]) => [*x, *y, *z, 0.0],
        Value::Color([r, g, b, a]) => [*a, *r, *g, *b],
        _ => return None,
    })
}

/// What BAE told a runner. (It keeps the effects, so that no other gets the number of
/// one. There are as many as effects in use.)
#[derive(Debug, Default)]
pub struct Told(HashMap<u64, Arc<EffectDef>>);

impl Told {
    /// Puts into a message about `layers` what the runner does not have yet.
    pub fn tell(&mut self, layers: &mut [CompLayer]) {
        each(layers, &mut |d| {
            if let Some(effect) = d.effect.take()
                && !self.0.contains_key(&d.id)
            {
                d.params = Some(param_streams(&effect));
                self.0.insert(d.id, effect);
            }
        });
    }
}

/// `f` of the effects of `layers` and of the comps they show.
pub fn each(layers: &mut [CompLayer], f: &mut impl FnMut(&mut Definition)) {
    for l in layers {
        l.definitions.iter_mut().for_each(&mut *f);
        if let Some(nested) = &mut l.nested {
            each(&mut nested.layers, f);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn effect(name: &str, params: Vec<EffectParamDef>) -> Arc<EffectDef> {
        Arc::new(EffectDef {
            match_name: name.into(),
            name: name.into(),
            category: String::new(),
            plugin: None,
            params,
            thread_safe: true,
            gpu: false,
        })
    }

    /// Two layers with one effect: the runner is told once, and not again with the next
    /// frame.
    #[test]
    fn a_runner_is_told_once() {
        let (blur, glow) = (effect("Blur", Vec::new()), effect("Glow", Vec::new()));
        let layers = |on: &[&Arc<EffectDef>]| -> Vec<CompLayer> {
            let one = |e: &&Arc<EffectDef>| {
                let mut layer = crate::ipc::layer_of(1);
                layer.definitions = vec![Definition::of((*e).clone())];
                layer
            };
            on.iter().map(one).collect()
        };
        let mut told = Told::default();
        let mut said = |on: &[&Arc<EffectDef>]| -> Vec<bool> {
            let mut message = layers(on);
            told.tell(&mut message);
            let bytes = serde_json::to_vec(&message).unwrap();
            let read: Vec<CompLayer> = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(read, layers(on));
            let there = |l: &CompLayer| l.definitions[0].params.is_some();
            read.iter().map(there).collect()
        };
        assert_eq!(said(&[&blur, &blur]), [true, false]);
        assert_eq!(said(&[&blur, &glow, &blur]), [false, true, false]);
        assert_eq!(said(&[&glow]), [false]);
    }

    /// Without an end a slider has no range: JSON has no infinity, and a message with one
    /// could not be read.
    #[test]
    fn endless_sliders_can_be_told() {
        let endless = EffectParamDef {
            id: 1,
            name: "Amount".into(),
            match_name: None,
            kind: ParamKind::Slider {
                valid_min: f64::NEG_INFINITY,
                valid_max: f64::INFINITY,
                slider_min: 0.0,
                slider_max: 1.0,
                precision: 1,
                integer: false,
                display: "none".into(),
            },
            default: Some(Value::Float(f64::INFINITY)),
            flags: Default::default(),
        };
        let params = param_streams(&effect("Endless", vec![endless]));
        let read =
            serde_json::from_slice::<Vec<ParamStream>>(&serde_json::to_vec(&params).unwrap());
        assert_eq!(read.unwrap(), params);
        assert_eq!((params[0].range, params[0].start), (None, None));
        assert_eq!(params[0].match_name, "Endless-0001");
    }
}
