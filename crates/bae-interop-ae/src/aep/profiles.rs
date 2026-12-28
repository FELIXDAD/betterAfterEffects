//! Color Profile Converter: its menus list the profiles of each computer, so AE keeps the two
//! chosen ones in the effect's own data, by name, with the profiles themselves; the values of
//! the menus say nothing (0). AE 26.2.1, a project with every profile of a computer chosen:
//!
//! | bytes | |
//! |---|---|
//! | 0–7 | 0 and 1 |
//! | 8–15 | what the input and the output is: -1 the project's working space, else a profile |
//! | 16–271, 272–527 | the names of the two, up to a zero |
//! | 528–535 | the lengths of the two profiles, 0 for the working space |
//! | 536–543 | zeros |
//! | 544– | the profiles there are, input first |

use bae_model::effect::{STATE_ATTR, param_attr};
use bae_model::{AttrSpec, EffectDef, EffectParamDef, ParamKind, PrimTree, Value};
use std::borrow::Cow;

pub(super) const EFFECT: &str = "ADBE ProfileToProfile";
const NAME: usize = 256;
const PROFILES: usize = 544;
const WORKING_SPACE: i32 = -1;
/// What BAE's menus add to a profile it does not have.
const NOTE: &str = " (not available)";

/// Profiles of a computer that are one of BAE's under another name.
const SAME: [(&str, &str); 2] = [
    (
        "ACES CG Linear (Academy Color Encoding System AP1)",
        "ACEScg ACES Working Space AMPAS S-2014-004",
    ),
    ("Display P3", "image P3"),
];

/// A menu and where its choice is.
struct Side {
    param: u32,
    /// What it is where it is a profile.
    chosen: i32,
    code: usize,
    name: usize,
    length: usize,
}

const SIDES: [Side; 2] = [
    Side {
        param: 1,
        chosen: -2,
        code: 8,
        name: 16,
        length: 528,
    },
    Side {
        param: 3,
        chosen: -3,
        code: 12,
        name: 16 + NAME,
        length: 532,
    },
];

impl Side {
    fn code(&self, state: &[u8]) -> Option<i32> {
        let bytes = state.get(self.code..self.code + 4)?;
        Some(i32::from_be_bytes(bytes.try_into().ok()?))
    }

    /// The place of the choice in `options` (from 1).
    fn choice(&self, state: &[u8], options: &[String]) -> Option<i64> {
        if self.code(state)? == WORKING_SPACE {
            return is_known(state).then_some(1);
        }
        let name = self.profile(state)?;
        let name = SAME.iter().find(|s| s.0 == name).map_or(name, |s| s.1);
        let same = |o: &String| o.strip_suffix(NOTE).unwrap_or(o) == name;
        Some(options.iter().position(same)? as i64 + 1)
    }

    /// The name of the profile, if it is one.
    fn profile<'s>(&self, state: &'s [u8]) -> Option<&'s str> {
        if !is_known(state) || self.code(state)? == WORKING_SPACE {
            return None;
        }
        let name = state[self.name..self.name + NAME]
            .split(|b| *b == 0)
            .next()?;
        std::str::from_utf8(name).ok().filter(|n| !n.is_empty())
    }
}

/// Whether `state` is laid out as above.
fn is_known(state: &[u8]) -> bool {
    state.len() >= PROFILES && state[..8] == [0, 0, 0, 0, 0, 0, 0, 1]
}

fn options(p: &EffectParamDef) -> &[String] {
    match &p.kind {
        ParamKind::Popup { options } => options,
        _ => &[],
    }
}

type Attrs = bae_model::AttrMap;

fn state(attrs: &Attrs) -> Option<&[u8]> {
    match attrs.get(STATE_ATTR)?.value.as_ref()? {
        Value::Bytes(state) => Some(state),
        _ => None,
    }
}

/// Sets the menus of an effect read from AE to the profiles in its data, and says which ones
/// BAE's menus do not have (a monitor's, say). Those are left at the default, the working
/// space, without a value: one would be a choice of the user's ([`choice`]).
pub(crate) fn show(match_name: &str, attrs: &mut Attrs, def: &EffectDef) -> Vec<String> {
    let Some(state) = state(attrs).filter(|_| match_name == EFFECT) else {
        return Vec::new();
    };
    let mut missing = Vec::new();
    let chosen = SIDES.map(|side| {
        let choice = def
            .param(side.param)
            .and_then(|p| side.choice(state, options(p)));
        let lacks = side.profile(state).filter(|_| choice.is_none());
        missing.extend(lacks.map(str::to_owned));
        (side.param, choice, lacks.is_some())
    });
    for (id, choice, lacks) in chosen {
        if let Some(choice) = choice {
            let value = AttrSpec::with_value(Value::Int(choice));
            attrs.insert(param_attr(id).into(), value);
        } else if lacks {
            attrs.remove(&param_attr(id));
        }
    }
    missing
}

/// `effect` with the profiles chosen in BAE in its data, made of what BAE knows of their
/// spaces ([`super::color::made`]; AE 26.2.1 draws by them as by its own, and only shows the
/// names). They are choices it has then ([`Choice::Kept`]). Where one cannot be made (a
/// film's, a camera's) it is as it was, for the writer to name.
pub(super) fn as_ae_keeps<'a>(effect: &'a PrimTree, def: Option<&EffectDef>) -> Cow<'a, PrimTree> {
    let attrs = &effect.spec.attrs;
    let old = state(attrs);
    // The name and the profile of each; neither for the working space.
    let mut sides: [Option<(String, Vec<u8>)>; 2] = [None, None];
    let mut made = false;
    let mut at = PROFILES;
    for (side, of) in SIDES.iter().zip(&mut sides) {
        let Some(p) = def.and_then(|d| d.param(side.param)) else {
            return Cow::Borrowed(effect);
        };
        let length = old.and_then(|s| s.get(side.length..side.length + 4));
        let length = length.map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
        let kept = old.and_then(|s| s.get(at..at.checked_add(length)?));
        at = at.saturating_add(length);
        let a = attrs.get(&param_attr(side.param));
        if a.is_some_and(|a| !a.keyframes.is_empty()) {
            return Cow::Borrowed(effect);
        }
        let chosen = a.and_then(|a| a.value.as_ref()?.as_f64());
        // Without a choice it is the one the data has, which BAE's menu may lack.
        let chosen = chosen.map(|v| v as i64);
        if chosen.is_some_and(|i| i <= 1) {
            continue;
        }
        if let Some(old) = old
            && (chosen.is_none() || side.choice(old, options(p)) == chosen)
            && let (Some(name), Some(kept)) = (side.profile(old), kept)
        {
            *of = Some((name.to_owned(), kept.to_vec()));
            continue;
        }
        let Some(chosen) = chosen else { continue };
        let name = usize::try_from(chosen - 1).ok();
        let Some(name) = name.and_then(|i| options(p).get(i)) else {
            return Cow::Borrowed(effect);
        };
        let Some(profile) = super::color::made(name).filter(|_| name.len() < NAME) else {
            return Cow::Borrowed(effect);
        };
        *of = Some((name.clone(), profile));
        made = true;
    }
    if !made {
        return Cow::Borrowed(effect);
    }
    let mut new = vec![0; PROFILES];
    new[7] = 1;
    for (side, of) in SIDES.iter().zip(sides) {
        let code = if of.is_some() {
            side.chosen
        } else {
            WORKING_SPACE
        };
        new[side.code..side.code + 4].copy_from_slice(&code.to_be_bytes());
        let Some((name, profile)) = of else { continue };
        new[side.name..side.name + name.len()].copy_from_slice(name.as_bytes());
        let length = (profile.len() as u32).to_be_bytes();
        new[side.length..side.length + 4].copy_from_slice(&length);
        new.extend(profile);
    }
    let mut out = effect.clone();
    let new = AttrSpec::with_value(Value::Bytes(new.into()));
    out.spec.attrs.insert(STATE_ATTR.into(), new);
    Cow::Owned(out)
}

/// What `a`, the choice of menu `p` of this effect, is to AE.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    /// The one its data has.
    Kept,
    /// The project's working space, which AE knows without a profile.
    WorkingSpace,
}

/// The choice of menu `p` where AE can have it, `None` for another profile: it needs the
/// profile itself.
pub(super) fn choice(attrs: &Attrs, match_name: &str, p: &EffectParamDef) -> Option<Choice> {
    let side = SIDES
        .iter()
        .find(|s| s.param == p.id && match_name == EFFECT)?;
    let a = attrs.get(&param_attr(p.id))?;
    let chosen = a.value.as_ref()?.as_f64()? as i64;
    if !a.keyframes.is_empty() {
        return None;
    }
    if side.choice(state(attrs)?, options(p)) == Some(chosen) {
        return Some(Choice::Kept);
    }
    (chosen == 1).then_some(Choice::WorkingSpace)
}

/// The effect's data for AE where a menu went back to the working space; `None`: as it is.
pub(super) fn data(match_name: &str, attrs: &Attrs, def: &EffectDef) -> Option<Vec<u8>> {
    let to_working_space = SIDES.map(|side| {
        let p = def.param(side.param);
        p.and_then(|p| choice(attrs, match_name, p)) == Some(Choice::WorkingSpace)
    });
    if to_working_space == [false; 2] {
        return None;
    }
    let old = state(attrs)?;
    let mut profiles = old.get(PROFILES..)?;
    let mut new = old[..PROFILES].to_vec();
    for (side, gone) in SIDES.iter().zip(to_working_space) {
        let length = old[side.length..side.length + 4].try_into().ok()?;
        let length = u32::from_be_bytes(length) as usize;
        let (profile, rest) = profiles.split_at_checked(length)?;
        profiles = rest;
        if gone {
            new[side.code..side.code + 4].copy_from_slice(&WORKING_SPACE.to_be_bytes());
            new[side.length..side.length + 4].fill(0);
            new[side.name] = 0;
        } else {
            new.extend(profile);
        }
    }
    Some(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(id: u32) -> EffectParamDef {
        let options = [
            "Project Working Space",
            "(-",
            "One RGB",
            "Film (not available)",
            "Two RGB",
        ];
        EffectParamDef {
            id,
            name: "Profile".into(),
            match_name: None,
            kind: ParamKind::Popup {
                options: options.map(str::to_owned).to_vec(),
            },
            default: None,
            flags: Default::default(),
        }
    }

    fn definition() -> EffectDef {
        EffectDef {
            match_name: EFFECT.into(),
            name: "Color Profile Converter".into(),
            category: "Utility".into(),
            plugin: None,
            params: vec![menu(1), menu(3)],
            thread_safe: true,
            gpu: true,
        }
    }

    /// As AE keeps `input` and `output` (`None`: the working space).
    fn kept(input: Option<&str>, output: Option<&str>) -> Vec<u8> {
        let mut out = vec![0; PROFILES];
        out[7] = 1;
        for ((side, name), code) in SIDES.iter().zip([input, output]).zip([-2i32, -3]) {
            let code = if name.is_some() { code } else { WORKING_SPACE };
            out[side.code..side.code + 4].copy_from_slice(&code.to_be_bytes());
            let name = name.unwrap_or_default().as_bytes();
            out[side.name..side.name + name.len()].copy_from_slice(name);
        }
        for (side, name) in SIDES.iter().zip([input, output]) {
            let profile = name.map(|n| format!("a profile, {n}")).unwrap_or_default();
            let length = (profile.len() as u32).to_be_bytes();
            out[side.length..side.length + 4].copy_from_slice(&length);
            out.extend(profile.as_bytes());
        }
        out
    }

    fn read(state: Vec<u8>) -> Attrs {
        let state = AttrSpec::with_value(Value::Bytes(state.into()));
        let mut attrs = Attrs::from([(STATE_ATTR.to_owned(), state)]);
        for id in [1, 3] {
            attrs.insert(param_attr(id).into(), AttrSpec::with_value(Value::Int(0)));
        }
        show(EFFECT, &mut attrs, &definition());
        attrs
    }

    fn chosen(attrs: &Attrs) -> [Option<f64>; 2] {
        [1, 3].map(|id| attrs.get(&param_attr(id))?.value.as_ref()?.as_f64())
    }

    #[test]
    fn menus_show_the_profiles_of_the_data() {
        let missing = |i, o| {
            let state = AttrSpec::with_value(Value::Bytes(kept(i, o).into()));
            let mut attrs = Attrs::from([(STATE_ATTR.to_owned(), state)]);
            show(EFFECT, &mut attrs, &definition())
        };
        let none: [String; 0] = [];
        assert_eq!(missing(Some("My Display"), None), ["My Display"]);
        assert_eq!(missing(Some("Film"), Some("Two RGB")), none);
        let read = |i, o| chosen(&read(kept(i, o)));
        assert_eq!(read(Some("One RGB"), Some("Two RGB")), [Some(3.), Some(5.)]);
        assert_eq!(read(None, Some("One RGB")), [Some(1.), Some(3.)]);
        assert_eq!(read(Some("Film"), None), [Some(4.), Some(1.)]);
        // A profile of that computer only: its menu stays, the other is set.
        assert_eq!(read(Some("My Display"), Some("Two RGB")), [None, Some(5.)]);
        let new = super::tests::read(vec![0; 548]);
        assert_eq!(chosen(&new), [Some(0.); 2]);
    }

    #[test]
    fn a_choice_goes_back_to_ae_as_it_was_or_as_the_working_space() {
        let def = definition();
        let mut attrs = read(kept(Some("One RGB"), Some("Two RGB")));
        let is = |attrs: &Attrs| [1, 3].map(|id| choice(attrs, EFFECT, &menu(id)));
        assert_eq!(is(&attrs), [Some(Choice::Kept); 2]);
        assert_eq!(data(EFFECT, &attrs, &def), None);
        // One BAE does not have stays in the data.
        let other = read(kept(Some("My Display"), Some("Two RGB")));
        assert_eq!(data(EFFECT, &other, &def), None);
        // The input is the working space now: its profile goes.
        attrs.insert(param_attr(1).into(), AttrSpec::with_value(Value::Int(1)));
        assert_eq!(is(&attrs), [Some(Choice::WorkingSpace), Some(Choice::Kept)]);
        let new = data(EFFECT, &attrs, &def).unwrap();
        assert_eq!(chosen(&read(new.clone())), [Some(1.), Some(5.)]);
        let as_ae = kept(None, Some("Two RGB"));
        assert_eq!(new[NAME * 2 + 16..], as_ae[NAME * 2 + 16..]);
        // Another profile needs the profile itself.
        attrs.insert(param_attr(3).into(), AttrSpec::with_value(Value::Int(3)));
        assert_eq!(is(&attrs)[1], None);
    }

    /// A profile chosen in BAE goes with a profile made of its space, next to the one the
    /// data had; one BAE cannot make stays as it was.
    #[test]
    fn a_choice_of_ours_comes_with_its_profile() {
        let menu = |id: u32| {
            let names = [
                "Project Working Space",
                "Adobe RGB (1998)",
                "One RGB",
                "sRGB IEC61966-2.1",
            ];
            EffectParamDef {
                kind: ParamKind::Popup {
                    options: names.map(str::to_owned).to_vec(),
                },
                ..self::menu(id)
            }
        };
        let def = EffectDef {
            params: vec![menu(1), menu(3)],
            ..definition()
        };
        let effect = |state: Option<Vec<u8>>, choices: [i64; 2]| {
            let mut spec = bae_model::PrimSpec::default();
            if let Some(state) = state {
                let state = AttrSpec::with_value(Value::Bytes(state.into()));
                spec.attrs.insert(STATE_ATTR.into(), state);
            }
            for (id, v) in [1, 3].into_iter().zip(choices) {
                let v = AttrSpec::with_value(Value::Int(v));
                spec.attrs.insert(param_attr(id).into(), v);
            }
            PrimTree {
                name: "effect".into(),
                spec,
                children: Vec::new(),
            }
        };
        let choices = |t: &PrimTree| {
            let of = |id| choice(&t.spec.attrs, EFFECT, def.param(id).unwrap());
            [of(1), of(3)]
        };
        // New, from sRGB to Adobe RGB, and to the working space.
        for picked in [[4, 2], [2, 1], [1, 4]] {
            let ours = effect(None, picked);
            let aes = as_ae_keeps(&ours, Some(&def)).into_owned();
            assert_eq!(choices(&aes), [Some(Choice::Kept); 2], "{picked:?}");
            assert_eq!(data(EFFECT, &aes.spec.attrs, &def), None);
            let has = state(&aes.spec.attrs).unwrap();
            let profiles = picked.iter().filter(|p| **p > 1).count();
            let mark = has[PROFILES..].windows(4).filter(|w| *w == b"acsp");
            assert_eq!((has[7], mark.count()), (1, profiles));
        }
        // Beside one of AE's own, whose profile stays.
        let ours = effect(Some(kept(Some("One RGB"), None)), [3, 4]);
        let aes = as_ae_keeps(&ours, Some(&def)).into_owned();
        assert_eq!(choices(&aes), [Some(Choice::Kept); 2]);
        let has = state(&aes.spec.attrs).unwrap();
        assert!(has[PROFILES..].starts_with(b"a profile, One RGB"));
        // One only that computer has stays too.
        let mut ours = effect(Some(kept(Some("My Display"), None)), [1, 4]);
        ours.spec.attrs.remove(&param_attr(1));
        let aes = as_ae_keeps(&ours, Some(&def)).into_owned();
        let has = state(&aes.spec.attrs).unwrap();
        assert_eq!(SIDES[0].profile(has), Some("My Display"));
        assert!(has[PROFILES..].starts_with(b"a profile, My Display"));
        // Nothing to make: as it was, and still to be named.
        for picked in [[1, 1], [3, 2]] {
            let ours = effect(None, picked);
            assert_eq!(*as_ae_keeps(&ours, Some(&def)), ours);
        }
    }
}
