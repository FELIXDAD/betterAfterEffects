//! Lumetri Color's data. AE keeps its curves, colour wheels, HSL key and the
//! menus of LUTs, looks and colour spaces in custom parameters (little-endian);
//! BAE has points, colours, numbers and menu choices for them.
//!
//! - RGB Curves (39: master, red, green, blue) and the five hue, saturation and
//!   luma curves: a record each of the curve's kind, how many points it has, and
//!   room for 32 of them (x, y).
//! - Split Toning (32: shadows, highlights): hue in degrees and amount. Wheels
//!   (47: shadows, midtones, highlights and one more) and the correction's (85:
//!   eight, of which 4 to 6 draw): hue, luminance (0.5: none) and amount.
//! - HSL Sliders (73): whether a colour is picked, then for hue, saturation and
//!   lightness the middle, half the width, half the width with the falloff, and
//!   whether it is on.
//! - Input LUT (95) and Look (96) by name, or a file by its path (4, 24); the
//!   menus' own numbers are not kept. The Look's colour space (129) by an id.

use crate::format::Interchange;
use bae_model::ColdSort as _;
use bae_model::effect::{ParamKind, param_attr};
use bae_model::{AttrSpec, EffectDef, PrimSpec, PrimTree, Value};
use std::borrow::Cow;
use std::path::{Path, PathBuf};

pub(crate) const EFFECT: &str = "ADBE Lumetri";
/// What AE has where there is no text.
const NONE: [u8; 2] = [0xfe, 0xfe];

/// The curves: parameter, AE's kind, channels.
const CURVES: [(u32, u32, usize); 6] = [
    (39, 0, 4),
    (42, 3, 1),
    (106, 3, 1),
    (108, 3, 1),
    (110, 2, 1),
    (112, 2, 1),
];
const POINTS: usize = 32;
const CURVE: usize = 8 + POINTS * 16;

/// A wheel: AE's parameter, where its record starts there, BAE's colour and
/// luminance.
struct Wheel {
    data: u32,
    at: usize,
    color: u32,
    light: Option<u32>,
}

const WHEELS: [Wheel; 6] = {
    const fn wheel(data: u32, at: usize, color: u32, light: Option<u32>) -> Wheel {
        Wheel {
            data,
            at,
            color,
            light,
        }
    }
    [
        wheel(SPLIT, 0, 1001, None),
        wheel(SPLIT, 16, 1002, None),
        wheel(47, 0, 1003, Some(1013)),
        wheel(47, 24, 1004, Some(1014)),
        wheel(47, 48, 1005, Some(1015)),
        wheel(CORRECTION, 5 * 24, 1016, None),
    ]
};
const SPLIT: u32 = 32;
const CORRECTION: u32 = 85;
/// BAE's colour of a wheel nobody moved.
const NEUTRAL: [f64; 4] = [0.5, 0.5, 0.5, 1.];

const KEY: u32 = 73;
const PICKED: u32 = 70;
/// BAE's widths of the key (degrees, percent, percent), falloff, and whether a
/// colour is picked; their defaults.
const WIDTHS: [(u32, f64, f64); 3] = [(1006, 360., 18.), (1007, 100., 5.), (1008, 100., 5.)];
const FALLOFF: (u32, f64) = (1009, 5.);
const ACTIVE: u32 = 1017;

/// The menus: BAE's (AE has it twice), AE's name and path.
const MENUS: [([u32; 2], u32, u32); 2] = [([5, 127], 95, 4), ([25, 128], 96, 24)];
/// The file of one's own that BAE keeps with the project, of each menu.
const FILES: [u32; 2] = [125, 126];
/// "[Custom]" there: a file of one's own.
const CUSTOM: usize = 2;
const SPACE: u32 = 130;
const SPACE_ID: u32 = 129;
/// Rec. 709 (Scene), a new effect's.
const DEFAULT_SPACE: usize = 27;
/// AE's ids of the colour spaces, in the menu's order.
const SPACES: [u128; 33] = [
    0x00000000000000000000000000000000,
    0x216cff19710706f193cebead932663a6,
    0x0be951ebd11087f51d75faf9ef5506a6,
    0xf0ddffdc7aae481d420ffd99dd128bbd,
    0xff8e6138db8db132ec8304b0c6848dc3,
    0xbf3b2f9888eebb562862ec47da5c11c5,
    0x44ff815b3aaaba9f813aa5805c0380d0,
    0x5e085c8729e86350305f6eb5e8c42f7b,
    0x73b65abe4c105726771dc44fe287f40e,
    0x8a4000e770b32e881aa76c7d2f235339,
    0x3fd7a86325a30cfd9bb6d708ea1bf3b3,
    0x0e9aef8a404be6301cc0b7c992ae820b,
    0x91a0493fd64b7e01e6bfde28719d1766,
    0x3742e70ddcd3dd206e04f8892ef5f876,
    0xb92da8668774229d79314abfc766a84a,
    0x10de89dc5b1256ef4c6106ea5eb1e5d9,
    0x63163dbef6438c3c1c67d433b7e3555e,
    0xc4b87c98df8c5e6588ef0facb2bff509,
    0x2040a88b52bec3ac956ffe36260253b8,
    0xdd9baf439ab80fa283429b513a2e3534,
    0x5b84bff9d3a85d92997040cb8ef8738c,
    0x3a5a0d35b9a6a84bf862b2be542b9ea6,
    0x56ca88eba1a06a8f375e9a9c4b92bd6e,
    0x5ee92cc683bc7308e7197c8b490ff69b,
    0xab255229f9855bd7ae4e3047e3237279,
    0x72af7eee75e590c91d14b9046cc16376,
    0x3491c4cd1e212af09af0a4e119768173,
    0xab48cf3566c1ce99d9a2e4a7df39d508,
    0x844afb4871740c4afe5b6634abe6b83c,
    0x8a87bde48afafc740e8d3ed9a3e17aab,
    0x8ac3df2d41ba51e276ca3ebbb8f5582b,
    0x6271b6b66d6cd7d6b64c1af80320a16a,
    0x48f89a208bd0455cdc984a34d4f96322,
];

fn attr(spec: &PrimSpec, id: u32) -> Option<&AttrSpec> {
    spec.attrs.get(&param_attr(id))
}

fn is_static(a: &AttrSpec) -> bool {
    a.keyframes.is_empty() && a.expression.is_none()
}

fn number(spec: &PrimSpec, id: u32) -> Option<f64> {
    attr(spec, id)?.value.as_ref()?.as_f64()
}

fn double(data: &[u8], at: usize) -> Option<f64> {
    Some(f64::from_le_bytes(data.get(at..at + 8)?.try_into().ok()?))
}

fn put(data: &mut [u8], at: usize, v: f64) {
    data[at..at + 8].copy_from_slice(&v.to_le_bytes());
}

/// `a` with each value made by `f`; `None` when one cannot be.
fn each(a: &AttrSpec, f: impl Fn(&Value) -> Option<Value>) -> Option<AttrSpec> {
    let mut a = a.clone();
    let keys = a.keyframes.values_mut().map(|k| &mut k.value);
    for v in a.value.iter_mut().chain(keys) {
        *v = f(v)?;
    }
    Some(a)
}

fn all(a: &AttrSpec, f: impl Fn(&Value) -> bool) -> bool {
    let keys = a.keyframes.values().map(|k| &k.value);
    a.value.iter().chain(keys).all(f)
}

/// BAE's points (channel, x, y) of a curve's data; a straight RGB curve has
/// none.
fn points(data: &[u8], channels: usize) -> Option<Vec<f64>> {
    if data.len() != channels * CURVE {
        return None;
    }
    let mut out = Vec::new();
    for (channel, record) in data.as_chunks::<CURVE>().0.iter().enumerate() {
        let count = u32::from_le_bytes(record[4..8].try_into().ok()?) as usize;
        let at = |i| Some([double(record, 8 + 16 * i)?, double(record, 16 + 16 * i)?]);
        let points: Vec<[f64; 2]> = (0..count.min(POINTS)).map(at).collect::<Option<_>>()?;
        if count > POINTS || points.iter().flatten().any(|v| !v.is_finite()) {
            return None;
        }
        if channels > 1 && points == [[0., 0.], [1., 1.]] {
            continue;
        }
        out.extend(points.iter().flat_map(|&[x, y]| [channel as f64, x, y]));
    }
    Some(out)
}

/// AE's data of the curve `param` with BAE's `points`; `None` where AE has no
/// room for them, or for another parameter.
pub(super) fn curve_data(param: &str, points: &[f64]) -> Option<Vec<u8>> {
    let id: u32 = param
        .strip_prefix(EFFECT)?
        .strip_prefix('-')?
        .parse()
        .ok()?;
    let (_, kind, channels) = *CURVES.iter().find(|c| c.0 == id)?;
    let (triples, []) = points.as_chunks::<3>() else {
        return None;
    };
    if triples.iter().any(|t| t[0] < 0. || t[0] >= channels as f64) {
        return None;
    }
    let mut out = vec![0; channels * CURVE];
    for (channel, record) in out.as_chunks_mut::<CURVE>().0.iter_mut().enumerate() {
        let own = triples.iter().filter(|t| t[0] == channel as f64);
        let mut own: Vec<[f64; 2]> = own.map(|&[_, x, y]| [x, y]).collect();
        own.cold_sort_by(|a, b| a[0].total_cmp(&b[0]));
        if own.len() > POINTS {
            return None;
        }
        // Without points AE has these two there all the same: an RGB curve is
        // the straight line through them, the others have none.
        let mut count = own.len();
        if own.is_empty() {
            own = vec![[0., 0.], [1., 1.]];
            count = if kind == 0 { 2 } else { 0 };
        }
        record[..4].copy_from_slice(&kind.to_le_bytes());
        record[4..8].copy_from_slice(&(count as u32).to_le_bytes());
        for (i, [x, y]) in own.into_iter().enumerate() {
            put(record, 8 + 16 * i, x);
            put(record, 16 + 16 * i, y);
        }
    }
    Some(out)
}

/// Hue (0 to 1), saturation and lightness, as the key has them.
fn hsl([r, g, b, _]: [f64; 4]) -> [f64; 3] {
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    let (chroma, light) = (hi - lo, (hi + lo) / 2.);
    if chroma <= 0. {
        return [0., 0., light];
    }
    let sector = if hi == r {
        (g - b) / chroma
    } else if hi == g {
        2. + (b - r) / chroma
    } else {
        4. + (r - g) / chroma
    };
    let sat = chroma / (1. - (2. * light - 1.).abs());
    [(sector / 6.).rem_euclid(1.), sat.min(1.), light]
}

fn rgb([hue, sat, light]: [f64; 3]) -> [f64; 4] {
    let chroma = (1. - (2. * light - 1.).abs()) * sat;
    let [r, g, b] = [0., 2. / 3., 1. / 3.].map(|offset| {
        let v = ((hue + offset).rem_euclid(1.) * 6. - 3.).abs() - 1.;
        light + (v.clamp(0., 1.) - 0.5) * chroma
    });
    [r, g, b, 1.]
}

/// The colour of a wheel by hue (degrees) and amount: only how far apart its
/// channels are counts.
fn wheel_color(hue: f64, amount: f64) -> [f64; 4] {
    if amount == 0. {
        return NEUTRAL;
    }
    let pure = rgb([hue / 360., 1., 0.5]);
    let [r, g, b, _] = pure.map(|v| 1. - amount * (1. - v));
    [r, g, b, 1.]
}

/// A new effect's data of a wheels parameter.
fn new_wheels(data: u32) -> Vec<u8> {
    let count = match data {
        SPLIT => return vec![0; 32],
        CORRECTION => 8,
        _ => 4,
    };
    [0., 0.5, 0.].map(f64::to_le_bytes).concat().repeat(count)
}

impl Wheel {
    fn amount_at(&self) -> usize {
        self.at + if self.data == SPLIT { 8 } else { 16 }
    }

    fn read_color(&self, data: &[u8]) -> Option<Value> {
        let (hue, amount) = (double(data, self.at)?, double(data, self.amount_at())?);
        Some(Value::Color(wheel_color(hue, amount)))
    }

    fn read_light(&self, data: &[u8]) -> Option<Value> {
        Some(Value::Float((double(data, self.at + 8)? - 0.5) * 200.))
    }

    fn write_color(&self, data: &mut [u8], color: [f64; 4]) {
        let [r, g, b, _] = color;
        let amount = r.max(g).max(b) - r.min(g).min(b);
        put(data, self.at, hsl(color)[0] * 360.);
        put(data, self.amount_at(), amount);
    }

    fn write_light(&self, data: &mut [u8], light: f64) {
        put(data, self.at + 8, 0.5 + light / 200.);
    }
}

/// Turns AE's data of a Lumetri effect just read into BAE's values. What BAE has
/// nothing for stays as AE's data too, and is written back.
/// `lost`: a parameter with something BAE does not draw.
pub(super) fn read(spec: &mut PrimSpec, lost: &mut dyn FnMut(&str)) {
    let bytes = |v: &Value| match v {
        Value::Bytes(b) => Some(b.to_vec()),
        _ => None,
    };
    for (id, _, channels) in CURVES {
        let key = param_attr(id);
        let read = |v: &Value| Some(Value::FloatList(points(&bytes(v)?, channels)?));
        if let Some(a) = spec.attrs.get(&key).and_then(|a| each(a, read)) {
            let straight = |v: &Value| matches!(v, Value::FloatList(n) if n.is_empty());
            if all(&a, straight) {
                spec.attrs.remove(&key);
            } else {
                spec.attrs.insert(key.into(), a);
            }
        }
    }
    for w in &WHEELS {
        let Some(a) = attr(spec, w.data).cloned() else {
            continue;
        };
        let color = each(&a, |v| w.read_color(&bytes(v)?));
        let light = w
            .light
            .map(|id| (id, each(&a, |v| w.read_light(&bytes(v)?))));
        for (id, a) in [(w.color, color)].into_iter().chain(light) {
            let new = |v: &Value| match v {
                Value::Float(v) => v.abs() < 1e-9,
                v => *v == Value::Color(NEUTRAL),
            };
            if let Some(a) = a.filter(|a| !all(a, new)) {
                spec.attrs.insert(param_attr(id).into(), a);
            }
        }
    }
    let moved = |data: &[u8], i: usize| {
        double(data, i * 24 + 8).is_some_and(|v| v != 0.5)
            || double(data, i * 24 + 16).is_some_and(|v| v != 0.)
    };
    let shows = |v: &Value| {
        bytes(v)
            .is_some_and(|d| moved(&d, 4) || moved(&d, 6) || double(&d, 5 * 24 + 8) != Some(0.5))
    };
    if attr(spec, CORRECTION).is_some_and(|a| !all(a, |v| !shows(v))) {
        lost("ADBE Lumetri-0085");
    }
    if attr(spec, KEY).is_some_and(|a| !is_static(a)) {
        lost("ADBE Lumetri-0073");
    }
    read_key(spec);
    let space = attr(spec, SPACE_ID).and_then(|a| bytes(a.value.as_ref()?));
    let space = space.and_then(|b| Some(u128::from_be_bytes(b.try_into().ok()?)));
    if let Some(i) = space.and_then(|id| SPACES.iter().position(|s| *s == id)) {
        spec.attrs.remove(&param_attr(SPACE_ID));
        if i + 1 != DEFAULT_SPACE {
            let choice = AttrSpec::with_value(Value::Float(i as f64 + 1.));
            spec.attrs.insert(param_attr(SPACE).into(), choice);
        }
    }
    // What BAE's values say all of needs no data beside them.
    for id in [SPLIT, 47, CORRECTION, KEY] {
        let kept = attr(spec, id).filter(|a| is_static(a));
        let Some(Value::Bytes(data)) = kept.and_then(|a| a.value.clone()) else {
            continue;
        };
        let mut rest = spec.clone();
        rest.attrs.remove(&param_attr(id));
        let again = match id {
            KEY => key_data(&rest),
            _ => match wheels_data(&rest, id) {
                Wheels::Data(a) => a.value.as_ref().and_then(bytes),
                _ => None,
            },
        };
        let again = again.unwrap_or_else(|| match id {
            KEY => NEW_KEY.concat(),
            _ => new_wheels(id),
        });
        if same_data(&data, &again, id == KEY) {
            *spec = rest;
        }
    }
}

/// Equal but for rounding.
fn same_data(a: &[u8], b: &[u8], key: bool) -> bool {
    if key {
        let f = |d: &[u8]| {
            let numbers = |r: &[u8]| {
                let r: Vec<f32> = r
                    .as_chunks()
                    .0
                    .iter()
                    .map(|b| f32::from_le_bytes(*b))
                    .collect();
                r
            };
            d[1..].chunks(13).flat_map(numbers).collect::<Vec<_>>()
        };
        let on = |d: &[u8]| (0..3).map(|i| d[13 + 13 * i]).collect::<Vec<_>>();
        return a.len() == 40
            && b.len() == 40
            && a[0] == b[0]
            && on(a) == on(b)
            && f(a).iter().zip(f(b)).all(|(x, y)| (x - y).abs() < 1e-5);
    }
    let close = |i| {
        let pair = double(a, i).zip(double(b, i));
        pair.is_some_and(|(x, y)| (x - y).abs() < 1e-9)
    };
    a.len() == b.len() && (0..a.len()).step_by(8).all(close)
}

/// A new effect's key: no colour picked.
const NEW_KEY: [&[u8]; 4] = [
    &[0],
    &[0, 0, 0, 0x3f, 0, 0, 0, 0, 0, 0, 0, 0, 1],
    &[0, 0, 0, 0x3f, 0, 0, 0, 0, 0, 0, 0, 0, 1],
    &[0, 0, 0, 0x3f, 0, 0, 0, 0, 0, 0, 0, 0, 1],
];

fn read_key(spec: &mut PrimSpec) {
    let data = attr(spec, KEY).filter(|a| is_static(a));
    let Some(Value::Bytes(data)) = data.and_then(|a| a.value.clone()) else {
        return;
    };
    if data.len() != 40 {
        return;
    }
    if data[0] == 0 {
        if attr(spec, PICKED).is_some() {
            let off = AttrSpec::with_value(Value::Bool(false));
            spec.attrs.insert(param_attr(ACTIVE).into(), off);
        }
        return;
    }
    let records: [([f32; 3], bool); 3] = std::array::from_fn(|i| {
        let r = &data[1 + 13 * i..14 + 13 * i];
        let f = |k: usize| f32::from_le_bytes(r[4 * k..4 * k + 4].try_into().expect("4 bytes"));
        ([f(0), f(1), f(2)], r[12] != 0)
    });
    let mut set = |id, v: f64| {
        let v = AttrSpec::with_value(Value::Float((v * 1e4).round() / 1e4));
        spec.attrs.insert(param_attr(id).into(), v);
    };
    let middle = records.map(|r| f64::from(r.0[0]));
    let falloff = f64::from(records[0].0[2] - records[0].0[1]) * 100.;
    for ((id, unit, _), ([_, half, _], on)) in WIDTHS.into_iter().zip(records) {
        // One switched off takes every value.
        let all = if id == WIDTHS[0].0 { 180. } else { 100. };
        let width = if on { f64::from(half) * unit } else { all };
        set(id, width);
    }
    set(FALLOFF.0, falloff);
    let picked = attr(spec, PICKED).and_then(|a| a.value.as_ref());
    let same = matches!(picked, Some(Value::Color(c)) if hsl(*c)
        .iter()
        .zip(middle)
        .all(|(a, b)| (a - b).abs() < 1. / 255.));
    if !same {
        let color = AttrSpec::with_value(Value::Color(rgb(middle)));
        spec.attrs.insert(param_attr(PICKED).into(), color);
    }
}

/// AE's data of the key; `None`: no colour is picked, or a value has keys.
fn key_data(spec: &PrimSpec) -> Option<Vec<u8>> {
    let ids = WIDTHS
        .map(|w| w.0)
        .into_iter()
        .chain([FALLOFF.0, PICKED, ACTIVE]);
    if !ids.filter_map(|id| attr(spec, id)).all(is_static) {
        return None;
    }
    let Some(Value::Color(color)) = attr(spec, PICKED).and_then(|a| a.value.as_ref()) else {
        return None;
    };
    let active = attr(spec, ACTIVE).and_then(|a| a.value.as_ref());
    let active = active.and_then(|v| v.as_bool().or(v.as_f64().map(|v| v != 0.)));
    if active == Some(false) {
        return None;
    }
    let falloff = number(spec, FALLOFF.0).unwrap_or(FALLOFF.1) / 100.;
    let mut out = vec![1];
    for ((id, unit, default), middle) in WIDTHS.into_iter().zip(hsl(*color)) {
        let half = number(spec, id).unwrap_or(default) / unit;
        for v in [middle, half, half + falloff] {
            out.extend((v as f32).to_le_bytes());
        }
        out.push(1);
    }
    Some(out)
}

/// What BAE's values of a wheels parameter are for AE.
enum Wheels {
    /// There are none: AE's data stays, if there is any.
    AsRead,
    /// An expression, or keys at other times than another wheel's.
    NotForAe,
    /// As in a new effect.
    New,
    Data(AttrSpec),
}

/// AE's data of the wheels parameter `data`.
fn wheels_data(spec: &PrimSpec, data: u32) -> Wheels {
    let wheels = || WHEELS.iter().filter(|w| w.data == data);
    let ids = || wheels().flat_map(|w| [Some(w.color), w.light].into_iter().flatten());
    let set: Vec<&AttrSpec> = ids().filter_map(|id| attr(spec, id)).collect();
    if set.is_empty() {
        return Wheels::AsRead;
    }
    let keyed: Vec<_> = set.iter().filter(|a| !a.keyframes.is_empty()).collect();
    let same_keys = |a: &&&AttrSpec| a.keyframes.keys().eq(keyed[0].keyframes.keys());
    if set.iter().any(|a| a.expression.is_some()) || !keyed.iter().all(same_keys) {
        return Wheels::NotForAe;
    }
    // What BAE has no value for stays as it was.
    let kept = attr(spec, data).filter(|a| is_static(a));
    let kept = match kept.and_then(|a| a.value.as_ref()) {
        Some(Value::Bytes(b)) if b.len() == new_wheels(data).len() => b.to_vec(),
        _ => new_wheels(data),
    };
    let build = |value: &dyn Fn(u32) -> Option<Value>| {
        let mut out = kept.clone();
        for w in wheels() {
            let color = match value(w.color) {
                Some(Value::Color(c)) => c,
                _ => NEUTRAL,
            };
            w.write_color(&mut out, color);
            if let Some(id) = w.light {
                w.write_light(&mut out, value(id).and_then(|v| v.as_f64()).unwrap_or(0.));
            }
        }
        Value::Bytes(out.into())
    };
    let at_rest = |id: u32| {
        let a = attr(spec, id)?;
        let first = || a.keyframes.values().next().map(|k| &k.value);
        a.value.as_ref().or_else(first).cloned()
    };
    let Some(first) = keyed.first() else {
        let value = build(&at_rest);
        return match value == Value::Bytes(new_wheels(data).into()) {
            true => Wheels::New,
            false => Wheels::Data(AttrSpec::with_value(value)),
        };
    };
    let mut out = (**first).clone();
    out.value = None;
    for (time, key) in &mut out.keyframes {
        key.value = build(&|id| match attr(spec, id)?.keyframes.get(time) {
            Some(k) => Some(k.value.clone()),
            None => at_rest(id),
        });
    }
    Wheels::Data(out)
}

/// Lumetri's `effect` with its values as AE's data, for the writer. A value AE
/// cannot have stays BAE's own, which the writer then names.
pub(super) fn as_ae_keeps<'a>(effect: &'a PrimTree, def: Option<&EffectDef>) -> Cow<'a, PrimTree> {
    let mut out = effect.clone();
    let spec = &effect.spec;
    let mut replace = |own: &[u32], data: u32, value: Option<AttrSpec>| {
        for id in own {
            out.spec.attrs.remove(&param_attr(*id));
        }
        if let Some(value) = value {
            out.spec.attrs.insert(param_attr(data).into(), value);
        }
    };
    for data in [SPLIT, 47, CORRECTION] {
        let wheels = WHEELS.iter().filter(|w| w.data == data);
        let own: Vec<u32> = wheels
            .flat_map(|w| [Some(w.color), w.light])
            .flatten()
            .collect();
        match wheels_data(spec, data) {
            Wheels::AsRead | Wheels::NotForAe => {}
            Wheels::Data(value) => replace(&own, data, Some(value)),
            Wheels::New => {
                replace(&own, data, None);
                replace(&[data], data, None);
            }
        }
    }
    let widths = WIDTHS.map(|w| w.0);
    if let Some(data) = key_data(spec) {
        replace(
            &widths,
            KEY,
            Some(AttrSpec::with_value(Value::Bytes(data.into()))),
        );
        replace(&[FALLOFF.0, ACTIVE], KEY, None);
    } else if widths
        .iter()
        .chain(&[FALLOFF.0])
        .all(|id| attr(spec, *id).is_none_or(is_static))
    {
        // Nothing is picked: the widths show nothing.
        replace(&widths, KEY, None);
        replace(&[FALLOFF.0, ACTIVE], KEY, None);
    }
    let choice = |ids: &[u32]| {
        let chosen = |id: &u32| {
            attr(spec, *id)
                .filter(|a| is_static(a))
                .and_then(|a| a.value.as_ref()?.as_f64())
        };
        ids.iter()
            .rev()
            .filter_map(chosen)
            .map(|v| v.round() as usize)
            .find(|v| *v != 1)
    };
    for (ids, name, path) in MENUS {
        let text = |id| matches!(attr(spec, id).and_then(|a| a.value.as_ref()), Some(Value::Bytes(b)) if b.len() > 2);
        match choice(&ids) {
            // None, or as the file it came from has it.
            None => replace(&ids, name, None),
            Some(CUSTOM) if text(path) || text(name) => replace(&ids, name, None),
            Some(i) if i > CUSTOM => {
                let option = def.and_then(|d| match &d.param(ids[0])?.kind {
                    ParamKind::Popup { options } => options.get(i - 1),
                    _ => None,
                });
                if let Some(option) = option {
                    let value = AttrSpec::with_value(as_text(option));
                    replace(&ids, name, Some(value));
                    replace(&[path], name, None);
                }
            }
            Some(_) => {}
        }
    }
    // BAE's own ([`place_luts`]).
    for file in FILES {
        let own = bytes(&spec.attrs, file).and_then(bae_color::lutfile::embedded_name);
        if own.is_some_and(|name| !name.is_empty()) {
            replace(&[file], file, None);
        }
    }
    if let Some(id) = choice(&[SPACE]).and_then(|i| SPACES.get(i.checked_sub(1)?)) {
        let id = AttrSpec::with_value(Value::Bytes(id.to_be_bytes().to_vec().into()));
        replace(&[SPACE], SPACE_ID, Some(id));
    }
    Cow::Owned(out)
}

/// AE's text `b` (UTF-16 with a 0 after it); `None` for none.
fn text(b: &[u8]) -> Option<String> {
    let units: Vec<u16> = (b.as_chunks().0.iter())
        .map(|u| u16::from_le_bytes(*u))
        .collect();
    let text = String::from_utf16(&units).ok()?;
    let text = text.trim_end_matches('\0');
    (*b != NONE && !text.is_empty()).then(|| text.to_owned())
}

fn as_text(s: &str) -> Value {
    let text = s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes);
    Value::Bytes(text.collect::<Vec<u8>>().into())
}

fn bytes(attrs: &Attrs, id: u32) -> Option<&[u8]> {
    match attrs.get(&param_attr(id))?.value.as_ref()? {
        Value::Bytes(b) => Some(b),
        _ => None,
    }
}

type Attrs = bae_model::AttrMap;

/// The folder a project's own LUTs are put into, next to its file.
fn folder(project: &Path) -> PathBuf {
    let name = project.file_stem().unwrap_or_default().to_string_lossy();
    project.with_file_name(format!("{name} LUT"))
}

/// The LUT menus' choices by AE's names, once the effect's definition is at
/// hand (`def`), and the files they name, where this computer has them (or the
/// folder of `project`). Returns the LUTs it has not, all files BAE does not
/// come with; the name of one that is in no menu stays as it is.
pub(crate) fn choose_luts(attrs: &mut Attrs, def: &EffectDef, project: &Path) -> Vec<String> {
    let mut luts = Vec::new();
    for ((ids, name, path), file) in MENUS.into_iter().zip(FILES) {
        let options = match def.param(ids[0]).map(|p| &p.kind) {
            Some(ParamKind::Popup { options }) => options.as_slice(),
            _ => return luts,
        };
        let named = bytes(attrs, name).and_then(text);
        let at = bytes(attrs, path).and_then(text);
        let Some(lut) = named.clone().or(at.clone()) else {
            continue;
        };
        let known = options.iter().position(|o| *o == lut);
        let chosen = known.map_or(CUSTOM, |i| i + 1);
        attrs.insert(
            param_attr(ids[0]).into(),
            AttrSpec::with_value(Value::Int(chosen as i64)),
        );
        if chosen != CUSTOM {
            attrs.remove(&param_attr(name));
        }
        let own = at.filter(|_| named.is_none()).and_then(|at| {
            // (A path of another system's too.)
            let name = at.rsplit(['/', '\\']).next()?;
            [
                PathBuf::from(&at),
                folder(project).join(name),
                project.with_file_name(name),
            ]
            .iter()
            .find_map(|p| bae_color::lutfile::embed(p).ok())
        });
        match own {
            Some(own) => {
                let own = AttrSpec::with_value(Value::Bytes(own.into()));
                attrs.insert(param_attr(file).into(), own);
            }
            None => luts.push(lut),
        }
    }
    luts
}

/// AE goes by the path of a LUT of one's own, where BAE keeps the file itself:
/// gives every Lumetri in `model` the path it has in an AE project saved as
/// `project`. Returns the files to write for that, next to the project; where
/// the one AE went by is still the same, that one stays.
pub fn place_luts(model: &mut Interchange, project: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut place = Place {
        folder: folder(project),
        files: Vec::new(),
    };
    model.prims.iter_mut().for_each(|t| place.tree(t));
    place.files
}

struct Place {
    folder: PathBuf,
    files: Vec<(PathBuf, Vec<u8>)>,
}

impl Place {
    fn tree(&mut self, t: &mut PrimTree) {
        let name = t.spec.attrs.get("match_name");
        if name.and_then(|a| a.value.as_ref()?.as_str()) == Some(EFFECT) {
            self.effect(&mut t.spec.attrs);
        }
        t.children.iter_mut().for_each(|c| self.tree(c));
    }

    fn effect(&mut self, attrs: &mut Attrs) {
        for ((ids, name, path), file) in MENUS.into_iter().zip(FILES) {
            let Some(own) = bytes(attrs, file) else {
                continue;
            };
            let chosen = |id: &u32| {
                let a = attrs.get(&param_attr(*id))?;
                a.value.as_ref()?.as_f64().map(|v| v.round() as usize)
            };
            let chosen = ids.iter().rev().filter_map(chosen).find(|v| *v != 1);
            // (The file without the menu shows too.)
            let shown = chosen == Some(CUSTOM)
                || ids.iter().all(|id| !attrs.contains_key(&param_attr(*id)));
            if shown {
                let at = bytes(attrs, path).and_then(text).map(PathBuf::from);
                let same = |p: &PathBuf| bae_color::lutfile::embed(p).is_ok_and(|f| f == own);
                let Some(at) = at.filter(same).or_else(|| self.file(own)) else {
                    continue;
                };
                let at = AttrSpec::with_value(as_text(&at.to_string_lossy()));
                attrs.insert(param_attr(path).into(), at);
                attrs.remove(&param_attr(name));
                attrs.remove(&param_attr(ids[1]));
                let custom = AttrSpec::with_value(Value::Float(CUSTOM as f64));
                attrs.insert(param_attr(ids[0]).into(), custom);
            }
            attrs.remove(&param_attr(file));
        }
    }

    /// Where the file kept as `own` goes: under its name, or with a number where
    /// another has it. `None` for one AE does not read.
    fn file(&mut self, own: &[u8]) -> Option<PathBuf> {
        let name = bae_color::lutfile::embedded_name(own)?;
        let data = &own[name.len() + 1..];
        // (A name, not a path.)
        let name = name.rsplit(['/', '\\']).next()?;
        let (stem, kind) = name.rsplit_once('.')?;
        if !kind.eq_ignore_ascii_case("cube") {
            return None;
        }
        for n in 1.. {
            let name = match n {
                1 => name.to_owned(),
                n => format!("{stem} {n}.{kind}"),
            };
            let at = self.folder.join(name);
            match self.files.iter().find(|(p, _)| *p == at) {
                Some((_, there)) if there == data => return Some(at),
                Some(_) => continue,
                None => {}
            }
            match std::fs::read(&at) {
                Ok(there) if there == data => return Some(at),
                Ok(_) => continue,
                Err(_) => {
                    self.files.push((at.clone(), data.to_vec()));
                    return Some(at);
                }
            }
        }
        None
    }
}
