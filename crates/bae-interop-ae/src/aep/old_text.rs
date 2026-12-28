//! Basic Text and Path Text (Obsolete). AE asks for their text, font, direction
//! and alignment in a window of its own and keeps them in the effect's own data
//! (`sdat`, AE 26.2.1): each as text with a 0 after it at its place, in the
//! computer's own characters (Simplified Chinese: GBK). BAE has parameters for
//! them (`bae_effects`, `categories/text/legacy.rs`); what else is in the data stays
//! as it was read.
use bae_model::effect::{STATE_ATTR, param_attr};
use bae_model::{AttrSpec, PrimSpec, PrimTree, Value};
use std::borrow::Cow;

pub(super) const BASIC: &str = "ADBE Basic Text2";
pub(super) const PATH: &str = "ADBE Path Text";

/// BAE's parameters, which AE has not: the text, the font by its PostScript name,
/// the direction (1 horizontal, 2 vertical, 3 all of it turned) and the alignment
/// (1 left, 2 center, 3 right).
const TEXT: u32 = 101;
const FONT: u32 = 102;
const DIRECTION: u32 = 103;
const ALIGNMENT: u32 = 104;

/// Where a kind of effect has what.
struct Data {
    size: usize,
    /// What a new effect's data has that is not 0.
    new: &'static [(usize, &'static [u8])],
    text: usize,
    /// The font's family, style and PostScript name.
    font: [usize; 3],
    /// Room for each of those (the text has 1025).
    room: usize,
}
const ROOM: usize = 1025;

fn data_of(effect: &str) -> Option<Data> {
    match effect {
        BASIC => Some(Data {
            size: 1804,
            new: &[(0, &[0, 0xff, 0x2b, 0xed, 4, 0, 0, 1]), (1802, &[1])],
            text: 8,
            font: [1033, 1289, 1545],
            room: 256,
        }),
        PATH => Some(Data {
            size: 16496,
            new: &[(0, &[0x0b, 0xed, 0xde, 0xd0, 8, 0]), (16440, &[1])],
            text: 6,
            font: [1031, 2056, 3081],
            room: ROOM,
        }),
        _ => None,
    }
}
/// The version of the data (those of older versions of AE are laid out otherwise).
const VERSION: usize = 4;
/// Basic Text's alignment (0 to 2, two bytes), whether it is vertical, and then
/// whether its characters are turned with it.
const ALIGNED: usize = 6;
const VERTICAL: usize = 1801;
const TURNED: usize = 1803;

/// Whether `id` is one of BAE's own.
pub(super) fn is_own(effect: &str, id: u32) -> bool {
    data_of(effect).is_some() && (TEXT..=ALIGNMENT).contains(&id)
}

/// Gives BAE's parameters what is in the data of `spec`, an effect of kind
/// `effect`.
pub(super) fn read(effect: &str, spec: &mut PrimSpec) {
    let Some(at) = data_of(effect) else { return };
    let state = spec.attrs.get(STATE_ATTR).and_then(|a| a.value.clone());
    let Some(Value::Bytes(state)) = state else {
        return;
    };
    if state.len() != at.size || state[..4] != at.new[0].1[..4] {
        return;
    }
    let string = |from: usize, room: usize| {
        let all = &state[from..from + room];
        let end = all.iter().position(|b| *b == 0).unwrap_or(room);
        decoded(&all[..end])
    };
    let text = Value::String(string(at.text, ROOM));
    spec.attrs
        .insert(param_attr(TEXT).into(), AttrSpec::with_value(text));
    if state[VERSION] != at.new[0].1[VERSION] {
        return;
    }
    let mut set = Vec::new();
    let [family, _, name] = at.font.map(|from| string(from, at.room));
    let font = if name.is_empty() { family } else { name };
    if !font.is_empty() {
        set.push((FONT, Value::String(font)));
    }
    if effect == BASIC {
        let direction = match (state[VERTICAL], state[TURNED]) {
            (0, _) => 1,
            (_, 0) => 2,
            _ => 3,
        };
        set.push((DIRECTION, Value::Int(direction)));
        let aligned = match state[ALIGNED..ALIGNED + 2] {
            [0, 1] => 2,
            [0, 2] => 3,
            _ => 1,
        };
        set.push((ALIGNMENT, Value::Int(aligned)));
    }
    for (id, v) in set {
        spec.attrs
            .insert(param_attr(id).into(), AttrSpec::with_value(v));
    }
}

/// `effect` with BAE's parameters in AE's data. One AE cannot have (a character
/// GBK has not, a text too long, keyframes) stays a parameter, which the writer then
/// names.
pub(super) fn as_ae_keeps<'a>(effect: &'a PrimTree, kind: &str) -> Cow<'a, PrimTree> {
    let Some(at) = data_of(kind) else {
        return Cow::Borrowed(effect);
    };
    let attrs = &effect.spec.attrs;
    let value = |id: u32| attrs.get(&param_attr(id)).and_then(|a| a.value.as_ref());
    // As BAE had these effects up to 0.2.3, with other parameters.
    if matches!(value(1), Some(Value::String(_))) {
        return Cow::Borrowed(effect);
    }
    let keyed = |id: u32| {
        let a = attrs.get(&param_attr(id));
        a.is_some_and(|a| !a.keyframes.is_empty())
    };
    if (TEXT..=ALIGNMENT).any(keyed) {
        return Cow::Borrowed(effect);
    }
    let mut state = match attrs.get(STATE_ATTR).and_then(|a| a.value.as_ref()) {
        Some(Value::Bytes(b)) if b.len() == at.size && b[VERSION] == at.new[0].1[VERSION] => {
            b.to_vec()
        }
        _ => {
            let mut new = vec![0; at.size];
            for (from, bytes) in at.new {
                new[*from..from + bytes.len()].copy_from_slice(bytes);
            }
            new
        }
    };
    let mut out = effect.clone();
    let put = |state: &mut Vec<u8>, from: usize, room: usize, text: &str| {
        let bytes = encoded(text).filter(|b| b.len() < room)?;
        state[from..from + room].fill(0);
        state[from..from + bytes.len()].copy_from_slice(&bytes);
        Some(())
    };
    let text = value(TEXT).and_then(Value::as_str).unwrap_or("Text");
    // (AE's lines end in a carriage return.)
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if put(&mut state, at.text, ROOM, &text).is_some() {
        out.spec.attrs.remove(&param_attr(TEXT));
    }
    let font = value(FONT).and_then(Value::as_str).unwrap_or("ArialMT");
    let [family, style, name] = at.font;
    let was = {
        let all = &state[name..name + at.room];
        let end = all.iter().position(|b| *b == 0).unwrap_or(at.room);
        decoded(&all[..end])
    };
    let done = was == font
        || put(&mut state, name, at.room, font).is_some()
            && put(&mut state, family, at.room, font).is_some()
            && put(&mut state, style, at.room, "Regular").is_some();
    if done {
        out.spec.attrs.remove(&param_attr(FONT));
    }
    if kind == BASIC {
        let number = |id, default| {
            let v = value(id).and_then(Value::as_f64);
            v.map_or(default, |v| v.round() as i64)
        };
        let direction = number(DIRECTION, 1);
        state[VERTICAL] = u8::from(direction != 1);
        state[TURNED] = u8::from(direction == 3);
        let aligned = (number(ALIGNMENT, 2) - 1).clamp(0, 2) as u8;
        state[ALIGNED..ALIGNED + 2].copy_from_slice(&[0, aligned]);
        out.spec.attrs.remove(&param_attr(DIRECTION));
        out.spec.attrs.remove(&param_attr(ALIGNMENT));
    }
    let state = AttrSpec::with_value(Value::Bytes(state.into()));
    out.spec.attrs.insert(STATE_ATTR.into(), state);
    Cow::Owned(out)
}

/// The two-byte characters of GBK from 0x8140 on, 191 for each first byte: their
/// Unicode, two bytes each (0: none).
static GBK: &[u8; 126 * 191 * 2] = include_bytes!("gbk.bin");

fn gbk() -> impl Iterator<Item = ([u8; 2], char)> {
    GBK.as_chunks::<2>()
        .0
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let c = char::from_u32(u32::from(u16::from_le_bytes(*c))).filter(|c| *c != '\0')?;
            Some(([0x81 + (i / 191) as u8, 0x40 + (i % 191) as u8], c))
        })
}

/// Text of a computer: GBK where that is what it is, else a character a byte.
pub(super) fn decoded(bytes: &[u8]) -> String {
    from_gbk(bytes).unwrap_or_else(|| bytes.iter().map(|b| char::from(*b)).collect())
}

/// `bytes` as GBK; `None`: they are not.
pub(super) fn from_gbk(bytes: &[u8]) -> Option<String> {
    let mut out = String::new();
    let mut rest = bytes;
    while let [first, more @ ..] = rest {
        rest = more;
        if first.is_ascii() {
            out.push(char::from(*first));
            continue;
        }
        let two = more.first().and_then(|second| {
            let i = usize::from(first.checked_sub(0x81)?) * 191;
            let i = i + usize::from(second.checked_sub(0x40)?);
            let c = GBK.as_chunks::<2>().0.get(i)?;
            char::from_u32(u32::from(u16::from_le_bytes(*c))).filter(|c| *c != '\0')
        });
        out.push(two?);
        rest = &more[1..];
    }
    Some(out)
}

fn encoded(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for c in text.chars() {
        match u8::try_from(c) {
            Ok(b) if b.is_ascii() => out.push(b),
            _ => out.extend(gbk().find(|(_, known)| *known == c)?.0),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_goes_through_gbk() {
        for text in ["Ag 1", "中文A", "第一行\r第二行", ""] {
            let bytes = encoded(text).unwrap();
            assert_eq!(decoded(&bytes), text);
        }
        assert_eq!(encoded("中").unwrap(), [0xd6, 0xd0]);
        // Not in it.
        assert_eq!(encoded("한"), None);
        assert_eq!(decoded(&[0x41, 0xe9]), "Aé");
    }
}
