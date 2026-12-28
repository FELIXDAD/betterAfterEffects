//! The switches of Essential Sound: each is an effect on the clip that belongs to it, and says so
//! (`sound:part`). The numbers are our own: Premiere's effects behind these switches are others.

use std::sync::Arc;

use bae_app::Registry;
use bae_model::effect::{ParamKind, param_attr};
use bae_model::{Command, CommandError, EffectDef, PrimPath, Transaction, Value};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::effect::{
    ApplyEffect, ApplyEffectParams, RemoveEffects, RemoveEffectsParams, effects_of, find_def,
};
use crate::util::{fail, set};

pub const PART: &str = "sound:part";
pub const AMOUNT: &str = "sound:amount";
pub const PRESET: &str = "sound:preset";

const HIGH_PASS: &str = "ADBE Aud HiLo";
const EQ: &str = "ADBE Param EQ";
const REVERB: &str = "ADBE Aud Reverb";
const COMPRESSOR: &str = "ADBE Aud Compressor";
const NOISE: &str = "BAE DeNoise";
const ESS: &str = "BAE DeEsser";
const ECHO: &str = "BAE DeReverb";

/// One after the other, however they were turned on: what is not to be heard goes first.
const ORDER: [&str; 9] = [
    "noise", "rumble", "hum", "echo", "ess", "dynamics", "eq", "vocal", "reverb",
];

pub struct SoundPart {
    defs: Arc<Registry<EffectDef>>,
}

impl SoundPart {
    /// The command, reading what the effects are from `defs`.
    pub fn new(defs: Arc<Registry<EffectDef>>) -> Self {
        Self { defs }
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct SoundPartParams {
    pub clips: Vec<PrimPath>,
    /// `noise`, `rumble`, `hum`, `ess`, `echo`, `dynamics`, `eq`, `vocal` or `reverb`.
    pub part: String,
    #[serde(default = "yes")]
    pub on: bool,
    /// 0 to 10; what it was, or 5, when left out.
    pub amount: Option<f64>,
    /// Which of the ways there are; the first when left out.
    pub preset: Option<String>,
    /// What the effect is, for one that is not among the program's (`noise`, `ess`, `echo`).
    #[serde(default)]
    pub definition: Option<EffectDef>,
}

fn yes() -> bool {
    true
}

/// Three bands of the equalizer: where, how wide, and how much louder (100: 24 dB).
fn bands(all: [[f64; 3]; 3]) -> Vec<(u32, f64)> {
    let band = |(i, [hz, wide, by]): (usize, [f64; 3])| {
        let first = 2 + 4 * i as u32;
        [
            (first, 1.0),
            (first + 1, hz),
            (first + 2, wide),
            (first + 3, by),
        ]
    };
    all.into_iter().enumerate().flat_map(band).collect()
}

/// The effect behind a switch, and its parameters. `None`: there is no such switch.
fn made(part: &str, amount: f64, preset: &str) -> Option<(&'static str, Vec<(u32, f64)>)> {
    let amount = amount.clamp(0.0, 10.0);
    Some(match part {
        "noise" => (NOISE, vec![(1, 10.0 * amount)]),
        "ess" => (ESS, vec![(1, 10.0 * amount)]),
        "echo" => (ECHO, vec![(1, 10.0 * amount)]),
        // What is lower than a voice goes.
        "rumble" => (HIGH_PASS, vec![(1, 1.0), (2, 40.0 + 12.0 * amount)]),
        // The mains and the first two above it.
        "hum" => {
            let by = -10.0 * amount;
            (
                EQ,
                bands([[50.0, 3.0, by], [100.0, 3.0, by], [150.0, 3.0, by]]),
            )
        }
        "dynamics" => (
            COMPRESSOR,
            vec![
                (1, -12.0 - 1.6 * amount),
                (2, 1.5 + 0.35 * amount),
                (4, 5.0),
                (5, 200.0),
                (7, 0.7 * amount),
            ],
        ),
        "eq" => {
            let own = match preset {
                "radio" => [
                    [120.0, 60.0, -100.0],
                    [1500.0, 60.0, 35.0],
                    [9000.0, 80.0, -100.0],
                ],
                "warmth" => [
                    [220.0, 40.0, 12.0],
                    [3500.0, 50.0, 14.0],
                    [9000.0, 50.0, 6.0],
                ],
                _ => [
                    [90.0, 40.0, -20.0],
                    [300.0, 40.0, -8.0],
                    [4500.0, 50.0, 14.0],
                ],
            };
            (EQ, bands(own))
        }
        "vocal" => {
            let own = match preset {
                "high" => [
                    [180.0, 40.0, -10.0],
                    [2800.0, 50.0, 14.0],
                    [6500.0, 50.0, 10.0],
                ],
                _ => [
                    [130.0, 40.0, 12.0],
                    [350.0, 40.0, -8.0],
                    [3200.0, 50.0, 12.0],
                ],
            };
            (EQ, bands(own))
        }
        "reverb" => {
            let [time, diffusion, decay, bright, wet] = match preset {
                "large" => [180.0, 80.0, 45.0, 20.0, 25.0],
                "outside" => [250.0, 60.0, 35.0, 2.0, 35.0],
                _ => [60.0, 75.0, 12.0, 15.0, 15.0],
            };
            let own = [
                (1, time),
                (2, diffusion),
                (3, decay),
                (4, bright),
                (5, 90.0),
                (6, wet),
            ];
            (REVERB, own.into())
        }
        _ => return None,
    })
}

impl Command for SoundPart {
    type Params = SoundPartParams;
    type Output = ();
    const ID: &'static str = "clip.sound_part";
    const TITLE: &'static str = "Essential Sound";
    const DESCRIPTION: &'static str = "Turn a switch of Essential Sound on or off for the sounds of clips: against noise, rumble, hum, sharp s sounds or echo, dynamics, an equalizer, a clearer voice, reverb. Each is an effect of its own on the clip.";

    fn run(&self, tx: &mut Transaction<'_>, p: SoundPartParams) -> Result<(), CommandError> {
        for clip in &p.clips {
            let all = effects_of(tx.stage(), clip);
            let place = |e: &PrimPath| {
                let view = tx.stage().prim(e)?;
                let part = view.value(PART)?.as_str()?;
                ORDER.iter().position(|own| *own == part)
            };
            let own_place = ORDER.iter().position(|own| *own == p.part);
            let own = all
                .iter()
                .find(|e| place(e) == own_place && own_place.is_some());
            let own = own.cloned();
            let index = all.iter().position(|e| place(e) > own_place);
            if !p.on {
                let effects: Vec<_> = own.into_iter().collect();
                if !effects.is_empty() {
                    RemoveEffects.run(tx, RemoveEffectsParams { effects })?;
                }
                continue;
            }
            let was = |attr: &str| tx.stage().prim(own.as_ref()?)?.value(attr).cloned();
            let amount = p.amount.or_else(|| was(AMOUNT)?.as_f64()).unwrap_or(5.0);
            let old = was(PRESET);
            let old = old.as_ref().and_then(Value::as_str);
            let preset = p.preset.as_deref().or(old).unwrap_or_default().to_owned();
            let (name, values) = made(&p.part, amount, &preset)
                .ok_or_else(|| fail(format!("there is no switch `{}`", p.part)))?;
            let def = find_def(&self.defs, name);
            let typed = |id: u32, value: f64| {
                let kind = def.as_ref().and_then(|d| Some(&d.param(id)?.kind));
                match kind {
                    Some(ParamKind::Popup { .. }) => Value::Int(value as i64),
                    Some(ParamKind::Checkbox) => Value::Bool(value != 0.0),
                    _ => Value::Float(value),
                }
            };
            let values = values.into_iter();
            let values = values.map(|(id, value)| (param_attr(id), typed(id, value)));
            let effect = match own {
                Some(effect) => {
                    for (attr, value) in values {
                        set(tx, &effect, &attr, value)?;
                    }
                    effect
                }
                None => {
                    let apply = ApplyEffectParams {
                        layers: vec![clip.clone()],
                        match_name: name.to_owned(),
                        values: values.collect(),
                        definition: p.definition.clone(),
                        name: None,
                        index,
                    };
                    let made = ApplyEffect::new(self.defs.clone()).run(tx, apply)?;
                    let effect = made.effects.into_iter().next();
                    effect.ok_or_else(|| fail("the clip took no effect"))?
                }
            };
            set(tx, &effect, PART, Value::String(p.part.clone()))?;
            set(tx, &effect, AMOUNT, Value::Float(amount))?;
            set(tx, &effect, PRESET, Value::String(preset))?;
        }
        Ok(())
    }
}
