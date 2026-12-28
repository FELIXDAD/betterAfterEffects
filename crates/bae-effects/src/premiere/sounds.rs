//! The audio effects of Premiere's panel: After Effects' own, which the mixer has. Where Premiere
//! has one for what is a setting of one of these, it is this one set so.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use bae_model::effect::param_attr;
use bae_model::{EffectDef, Value};

use crate::Builtin;

pub struct Sound {
    /// Names it in the panel.
    pub id: &'static str,
    pub match_name: &'static str,
    /// Premiere's category; none for those behind them.
    pub category: &'static str,
    pub name: &'static str,
    pub name_zh: &'static str,
    values: &'static [(u32, f64)],
}

const fn own(
    match_name: &'static str,
    category: &'static str,
    [name, name_zh]: [&'static str; 2],
) -> Sound {
    Sound {
        id: match_name,
        match_name,
        category,
        name,
        name_zh,
        values: &[],
    }
}

const fn set(id: &'static str, of: Sound, values: &'static [(u32, f64)]) -> Sound {
    Sound { id, values, ..of }
}

const LEVELS: &str = "Amplitude and Compression";
const FILTERS: &str = "Filter and EQ";
const REPAIR: &str = "Noise Reduction/Restoration";
const PASS: &str = "ADBE Aud HiLo";
const MIXER: &str = "ADBE Aud Stereo Mixer";

#[rustfmt::skip]
pub const SOUNDS: [Sound; 21] = [
    own("ADBE Aud Compressor", LEVELS, ["Compressor", "压缩程序"]),
    own("BAE DeEsser", LEVELS, ["DeEsser", "消除齿音"]),
    own("ADBE Aud Gate", LEVELS, ["Gate", "门"]),
    own("ADBE Aud Delay", "Delay and Echo", ["Delay", "延迟"]),
    own("ADBE Aud BT", FILTERS, ["Bass & Treble", "低音和高音"]),
    own("ADBE Param EQ", FILTERS, ["Parametric EQ", "参数均衡"]),
    set("highpass", own(PASS, FILTERS, ["Highpass", "高通"]), &[(1, 1.0), (2, 120.0)]),
    set("lowpass", own(PASS, FILTERS, ["Lowpass", "低通"]), &[(1, 2.0), (2, 8000.0)]),
    own("ADBE Aud_Flange", "Modulation", ["Flange & Chorus", "变调与合声"]),
    own("ADBE Aud Modulator", "Modulation", ["Modulator", "调制器"]),
    own("BAE DeNoise", REPAIR, ["DeNoise", "降噪"]),
    own("BAE DeReverb", REPAIR, ["DeReverb", "减少混响"]),
    own("ADBE Aud Reverb", "Reverb", ["Reverb", "混响"]),
    own("ADBE Aud Distortion", "Special", ["Distortion", "扭曲"]),
    own("ADBE Aud Tone", "Special", ["Tone", "音调"]),
    set("balance", own(MIXER, "", ["Balance", "平衡"]), &[]),
    // (A channel in the middle goes to both sides with half of it.)
    set("fill_left", own(MIXER, "", ["Fill Left with Right", "用右侧填充左侧"]), &[(1, 0.0), (2, 200.0), (4, 0.0)]),
    set("fill_right", own(MIXER, "", ["Fill Right with Left", "用左侧填充右侧"]), &[(1, 200.0), (2, 0.0), (3, 0.0)]),
    set("invert", own(MIXER, "", ["Invert", "反相"]), &[(5, 1.0)]),
    set("mute", own(MIXER, "", ["Mute", "静音"]), &[(1, 0.0), (2, 0.0)]),
    set("swap", own(MIXER, "", ["Swap Channels", "互换通道"]), &[(3, 100.0), (4, -100.0)]),
];

/// The one the panel calls `id`.
pub fn sound(id: &str) -> Option<&'static Sound> {
    SOUNDS.iter().find(|s| s.id == id)
}

/// BAE's own effects of sounds, which After Effects does not have.
pub fn repairs() -> &'static [Builtin] {
    static ALL: OnceLock<[Builtin; 3]> = OnceLock::new();
    ALL.get_or_init(crate::categories::audio::repair::all)
}

fn known(match_name: &str) -> Option<&'static Builtin> {
    let own = repairs().iter().find(|b| b.info.match_name == match_name);
    own.or_else(|| crate::get(match_name))
}

/// Whether `match_name` is an effect of sounds.
pub fn is_sound(match_name: &str) -> bool {
    known(match_name).is_some_and(|b| b.info.category == "Audio")
}

impl Sound {
    /// What it is, for a command that does not find it among After Effects'.
    pub fn definition(&self) -> Option<&'static EffectDef> {
        let mut own = repairs().iter().map(|b| b.def());
        own.find(|d| d.match_name == self.match_name)
    }

    /// What is not as the effect has it at first.
    pub fn values(&self) -> BTreeMap<String, Value> {
        let def = known(self.match_name).map(|b| b.registered_def());
        let typed = |id: u32, value: f64| {
            let param = def.as_ref()?.param(id)?;
            Some(match param.default {
                Some(Value::Int(_)) => Value::Int(value as i64),
                Some(Value::Bool(_)) => Value::Bool(value != 0.0),
                _ => Value::Float(value),
            })
        };
        let all = self.values.iter();
        all.filter_map(|(id, value)| Some((param_attr(*id), typed(*id, *value)?)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each is there, once, and what it is set to is a parameter it has.
    #[test]
    fn they_are_what_they_say() {
        for (i, s) in SOUNDS.iter().enumerate() {
            assert!(is_sound(s.match_name), "{}", s.name);
            assert_eq!(s.values().len(), s.values.len(), "{}", s.name);
            assert!(!SOUNDS[..i].iter().any(|o| o.id == s.id || o.name == s.name));
        }
        assert!(!is_sound("ADBE Gaussian Blur 2"));
        // Three are not After Effects': they bring what they are.
        let brings = SOUNDS.iter().filter(|s| s.definition().is_some());
        assert_eq!(brings.count(), repairs().len());
        assert!(crate::get("BAE DeNoise").is_none());
        assert!(crate::registries::clip_only("BAE DeNoise").is_some());
        let invert = sound("invert").unwrap().values();
        assert_eq!(invert["param:0005"], Value::Bool(true));
    }
}
