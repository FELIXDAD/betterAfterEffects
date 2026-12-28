//! Effect definitions as AE keeps them (`parT`): the parameter count
//! (`parn`), then per parameter its matchName (`tdmn`, `<effect>-NNNN`), its
//! definition (`pard`, the SDK's `PF_ParamDef`, big-endian) and for some
//! kinds a string (`pdnm`: a popup's items `A|B|C`, a checkbox's or button's
//! caption). Projects (`EfdG`) and presets (`.ffx`) carry them for effects
//! AE defines from XML, the pseudo effects (`Pseudo/…`, Dropdown Menu
//! Controls among them): with them BAE shows and keeps such an effect like
//! AE, which draws nothing for it.
//!
//! `pard`: the UI flags (`PF_PUI_*`) at 4, the kind (`PF_Param_*`) at 15, the
//! name (NUL-terminated, 32 bytes) at 16, the flags (`PF_ParamFlag_*`) at 48
//! and the kind's own fields from 56 (the bytes past them are left over from
//! the previous parameter). Worked out against AE 26's `PresetEffects.xml`
//! and the presets it ships.

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};

use bae_model::{EffectDef, EffectParamDef, ParamFlags, ParamKind, Value};
use flate2::write::DeflateEncoder;

use super::{Chunk, Fields, nested_utf8, old_text, parse_chunks};
use crate::names;
use bae_model::effect::OWN_LAYER;

// `PF_Param_*`.
const LAYER: u8 = 0;
const SLIDER: u8 = 1;
const FIX_SLIDER: u8 = 2;
const ANGLE: u8 = 3;
const CHECKBOX: u8 = 4;
const COLOR: u8 = 5;
const POINT: u8 = 6;
const POPUP: u8 = 7;
const FLOAT_SLIDER: u8 = 10;
const ARBITRARY: u8 = 11;
const PATH: u8 = 12;
const GROUP_START: u8 = 13;
const GROUP_END: u8 = 14;
const BUTTON: u8 = 15;
const POINT_3D: u8 = 18;

// `PF_PUI_*`.
const PUI_CONTROL: u32 = 1 << 1;
const PUI_DISABLED: u32 = 1 << 5;
const PUI_INVISIBLE: u32 = 1 << 9;
// `PF_ParamFlag_*`.
const CANNOT_TIME_VARY: u32 = 1 << 1;
const COLLAPSE_TWIRLY: u32 = 1 << 5;
const SUPERVISE: u32 = 1 << 6;
// `PF_ValueDisplayFlag_*`.
const DISPLAY_PERCENT: u16 = 1;
const DISPLAY_PIXEL: u16 = 2;

pub use bae_model::effect::is_pseudo;

/// One parameter of a `parT`: its matchName, `pard` and `pdnm`.
type Entry<'d> = (String, Option<&'d [u8]>, Option<String>);

/// The parameters of a `parT`, in its order.
fn entries<'d>(part: &Chunk<'d>) -> Vec<Entry<'d>> {
    let mut out: Vec<Entry<'_>> = Vec::new();
    for c in &part.children {
        if c.is(b"tdmn") {
            out.push((Fields(c.data).cstr(0, c.data.len()), None, None));
        } else if let Some(last) = out.last_mut() {
            if c.is(b"pard") {
                last.1 = Some(c.data);
            } else if c.is(b"pdnm") {
                last.2 = Some(text(c.data));
            }
        }
    }
    out
}

/// The definition of effect `match_name` in `sspc`: its name (`fnam`) and
/// parameters (`parT`).
pub(super) fn definition(match_name: &str, sspc: &Chunk<'_>) -> Option<EffectDef> {
    let part = sspc.list_child(b"parT")?;
    let name = sspc
        .child(b"fnam")
        .map(|f| text(f.data))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| match_name.to_owned());
    let entries = entries(part);
    // AE on Windows has the names in the computer's own characters, on a Mac
    // in UTF-8. (One alone may be read as either: 摇 in GBK is Ҡ.)
    let mut names = entries
        .iter()
        .filter_map(|(_, pard, _)| name_of(pard.as_ref()?));
    let own_characters = names.any(|name| !is_utf8(name));
    let params: Vec<EffectParamDef> = entries
        .into_iter()
        .filter_map(|(mn, pard, pdnm)| {
            let pard = pard?;
            let mut p = param(&mn, pard, pdnm.as_deref())?;
            if own_characters && let Some(name) = name_of(pard) {
                // (The field's end may cut a character in two.)
                let whole = &name[..name.len().min(NAME - 1)];
                p.name = old_text::from_gbk(name)
                    .or_else(|| old_text::from_gbk(whole).filter(|_| name.len() == NAME))
                    .unwrap_or_else(|| old_text::decoded(name));
            }
            Some(p)
        })
        .collect();
    Some(EffectDef {
        match_name: match_name.to_owned(),
        name,
        category: String::new(),
        plugin: None,
        params,
        // Nothing to draw.
        thread_safe: true,
        gpu: false,
    })
}

/// The bytes of a parameter's name in its `pard`; `None`: it has none.
fn name_of(pard: &[u8]) -> Option<&[u8]> {
    let field = pard.get(16..48.min(pard.len()))?;
    let name = field.split(|b| *b == 0).next()?;
    (!name.is_empty()).then_some(name)
}

/// Whether `name` is UTF-8, but for a last character the field's end cuts.
fn is_utf8(name: &[u8]) -> bool {
    match std::str::from_utf8(name) {
        Ok(_) => true,
        Err(e) => e.error_len().is_none() && name.len() == NAME && e.valid_up_to() > 0,
    }
}

/// The longest name a `pard` has room for.
const NAME: usize = 31;

/// The pseudo effects' definitions a project carries, once each (`EfdG`: per
/// effect an `EfDf` with its matchName, `tdmn`, and its definition, `sspc`).
pub(super) fn project_definitions(root: &[Chunk<'_>]) -> HashMap<String, EffectDef> {
    let mut out = all_definitions(root);
    out.retain(|mn, _| is_pseudo(mn));
    out
}

/// Every effect's definition a project carries (`EfdG`), AE's own effects
/// too.
pub(super) fn all_definitions(root: &[Chunk<'_>]) -> HashMap<String, EffectDef> {
    fn find<'c, 'a>(chunks: &'c [Chunk<'a>]) -> Option<&'c Chunk<'a>> {
        chunks
            .iter()
            .find(|c| c.is_list(b"EfdG"))
            .or_else(|| chunks.iter().find_map(|c| find(&c.children)))
    }
    let mut out = HashMap::new();
    let Some(group) = find(root) else {
        return out;
    };
    for def in group.children.iter().filter(|c| c.is_list(b"EfDf")) {
        let Some(mn) = def
            .child(b"tdmn")
            .map(|m| Fields(m.data).cstr(0, m.data.len()))
        else {
            continue;
        };
        if let Some(d) = def.list_child(b"sspc").and_then(|s| definition(&mn, s)) {
            out.insert(mn, d);
        }
    }
    out
}

/// A plug-in's effect as an AE project defines it.
pub(super) struct Kept {
    pub(super) def: EffectDef,
    /// The parameter list (`parT`), as it was.
    pub(super) part: Vec<u8>,
}

/// The `/project` attribute the definition of a plug-in's effect is kept in
/// ([`plug_ins`]).
fn kept_name(match_name: &str) -> String {
    names::encode_names(&[KEPT, match_name])
}
const KEPT: &str = "effect definition";

/// The effect whose definition `attr` keeps.
pub(super) fn kept_effect(attr: &str) -> Option<String> {
    let [kept, effect] = &mut names::decode(attr)?[..] else {
        return None;
    };
    (kept.match_name == KEPT).then(|| std::mem::take(&mut effect.match_name))
}

/// Whether `attr` of `/project` keeps an effect's definition.
pub(crate) fn is_kept(attr: &str) -> bool {
    kept_effect(attr).is_some()
}

/// The definition of `match_name` in `data` ([`plug_ins`]).
pub(super) fn kept(match_name: &str, data: &[u8]) -> Option<Kept> {
    let chunks = inflate(data)?;
    let sspc = Chunk {
        id: *b"LIST",
        list: Some(*b"sspc"),
        data: &chunks,
        children: parse_chunks(&chunks, 0).ok()?,
    };
    let part = sspc.list_child(b"parT")?;
    let mut def = definition(match_name, &sspc)?;
    // Custom data's default follows the parameter.
    let mut param = None;
    for c in &part.children {
        if c.is(b"tdmn") {
            param = super::param_key(&Fields(c.data).cstr(0, c.data.len())).map(|(id, _)| id);
        } else if c.is(b"aRbp") {
            let id = param.map(|id| id as u32);
            if let Some(p) = def.params.iter_mut().find(|p| Some(p.id) == id) {
                p.default = Some(Value::Bytes(c.data.to_vec().into()));
            }
        }
    }
    Some(Kept {
        def,
        part: part.data.to_vec(),
    })
}

pub(super) fn deflate(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    out.write_all(data).ok()?;
    out.finish().ok()
}

pub(super) fn inflate(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    // More than any plug-in's definition or footage's record has.
    let limit = 64 << 20;
    flate2::read::DeflateDecoder::new(data)
        .take(limit)
        .read_to_end(&mut out)
        .ok()?;
    Some(out)
}

/// The definitions a project has of effects AE does not come with: attribute
/// and value to keep each in, its name (`fnam`) and parameter list (`parT`)
/// deflated. Written back as they are, AE has the parameters' names, kinds,
/// ranges and menus whether or not the plug-in is installed here. AE lists
/// the parameters of an effect's first instance and of its definition
/// (`EfdG`); the other instances' lists are empty.
pub(super) fn plug_ins(root: &[Chunk<'_>]) -> BTreeMap<String, Value> {
    fn find(chunks: &[Chunk<'_>], out: &mut BTreeMap<String, Value>) {
        let mut effect = None;
        for c in chunks {
            if c.is(b"tdmn") {
                effect = Some(Fields(c.data).cstr(0, c.data.len()));
            } else if c.is_list(b"sspc") {
                if let Some(mn) = effect.take()
                    && let Some(part) = c.list_child(b"parT").filter(|p| !p.data.is_empty())
                    && !is_pseudo(&mn)
                    && !super::write::is_aes_own(&mn)
                    && let name = kept_name(&mn)
                    && !out.contains_key(&name)
                    && let Some(data) = deflated(c, part)
                {
                    out.insert(name, Value::Bytes(data.into()));
                }
            } else {
                find(&c.children, out);
            }
        }
    }
    fn deflated(sspc: &Chunk<'_>, part: &Chunk<'_>) -> Option<Vec<u8>> {
        let mut chunks = Vec::new();
        let mut write = |head: &[u8], kind: &[u8], data: &[u8]| {
            let len = kind.len() + data.len();
            chunks.extend_from_slice(head);
            chunks.extend_from_slice(&(len as u32).to_be_bytes());
            chunks.extend_from_slice(kind);
            chunks.extend_from_slice(data);
            chunks.extend_from_slice(&[0][..len & 1]);
        };
        if let Some(name) = sspc.child(b"fnam") {
            write(b"fnam", b"", name.data);
        }
        write(b"LIST", b"parT", part.data);
        deflate(&chunks)
    }
    let mut out = BTreeMap::new();
    find(root, &mut out);
    out
}

/// What a parameter is when an effect in the file has no stream for it: AE
/// leaves out a parameter that is at its default.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Unset {
    /// A number (popups and checkboxes too, as AE stores them) or a color.
    Value(Value),
    /// A 2D or 3D point, a fraction of the layer's size.
    Point(Vec<f64>),
    /// The layer the effect is on (`PF_LayerDefault_MYSELF`).
    OwnLayer,
    /// One of the layer's masks, by its 1-based index (Stroke's Path: 1,
    /// Audio Waveform's: 2).
    Mask(u32),
}

/// What each effect's parameters are without a stream, by the effect's
/// matchName, then the parameter's. Parameters that default to nothing (no
/// layer, no mask) or have no value (groups, buttons, custom data) are left
/// out.
pub(super) fn unset(chunks: &[Chunk<'_>], out: &mut HashMap<String, Vec<(String, Unset)>>) {
    let mut effect = None;
    for c in chunks {
        if c.is(b"tdmn") {
            effect = Some(Fields(c.data).cstr(0, c.data.len()));
        } else if c.is_list(b"sspc") {
            if let (Some(effect), Some(part)) = (effect.take(), c.list_child(b"parT")) {
                out.entry(effect).or_insert_with(|| {
                    entries(part)
                        .into_iter()
                        .filter_map(|(mn, pard, _)| {
                            let value = unset_param(&mn, pard?)?;
                            Some((mn, value))
                        })
                        .collect()
                });
            }
        } else if !c.children.is_empty() {
            unset(&c.children, out);
        }
    }
}

/// [`unset`] for one parameter: the default the project's own definition
/// says, whatever the plug-in's is now (AE 26, checked with a project whose
/// definitions were changed). A definition's value field (at 56) is only
/// what one instance had.
fn unset_param(mn: &str, pard: &[u8]) -> Option<Unset> {
    let p = param(mn, pard, None)?;
    match (&p.kind, p.flags.default_ref) {
        (ParamKind::Layer, OWN_LAYER) => return Some(Unset::OwnLayer),
        (ParamKind::Path, mask @ 1..) => return Some(Unset::Mask(mask as u32)),
        (ParamKind::Popup { .. }, _) => {
            let f = Fields(pard);
            let (value, items, default) = (f.u32(56)?, f.u16(60)?, f.u16(62)?);
            // A menu the plug-in fills while it runs (OCIO's color spaces):
            // the definition's one item and default say nothing, its value
            // is where the plug-in starts it.
            let chosen = if (1..=u32::from(items)).contains(&value) {
                u32::from(default)
            } else {
                value
            };
            return Some(Unset::Value(Value::Float(f64::from(chosen))));
        }
        _ => {}
    }
    Some(match p.default? {
        Value::Bool(b) => Unset::Value(Value::Float(f64::from(u8::from(b)))),
        Value::Int(i) => Unset::Value(Value::Float(i as f64)),
        Value::Vec2(v) => Unset::Point(v.to_vec()),
        Value::Vec3(v) => Unset::Point(v.to_vec()),
        v => Unset::Value(v),
    })
}

/// A name chunk's text: `Utf8` + length + bytes, or (older files) a
/// NUL-terminated string, in the computer's own characters if it is not UTF-8.
pub(super) fn text(data: &[u8]) -> String {
    nested_utf8(data).unwrap_or_else(|| {
        let text = data.split(|b| *b == 0).next().unwrap_or(&[]);
        match std::str::from_utf8(text) {
            Ok(text) => text.to_owned(),
            Err(_) => old_text::decoded(text),
        }
    })
}

/// Parameter `mn` (`<effect>-NNNN`; 0, the effect's own layer, is none).
pub(super) fn param(mn: &str, pard: &[u8], pdnm: Option<&str>) -> Option<EffectParamDef> {
    let id: u32 = match super::paint::PARAMS.iter().find(|(name, _)| *name == mn) {
        Some((_, id)) => *id as u32,
        None => mn.rsplit_once('-')?.1.parse().ok().filter(|id| *id > 0)?,
    };
    let f = Fields(pard);
    let ui = f.u32(4).unwrap_or(0);
    let flags = f.u32(48).unwrap_or(0);
    let fixed = |at: usize| f.i32(at).map(|v| f64::from(v) / 65536.0);
    let display = |at: usize| {
        let d = f.u16(at).unwrap_or(0);
        if d & DISPLAY_PERCENT != 0 {
            "percent"
        } else if d & DISPLAY_PIXEL != 0 {
            "pixels"
        } else {
            "none"
        }
        .to_owned()
    };
    let mut relative = false;
    let default_ref = match f.u8(15)? {
        // `PF_LayerDef`'s default, at 128: -1 the effect's own layer, 0 none.
        LAYER => f.i32(128).filter(|d| *d == OWN_LAYER).unwrap_or(0),
        // `PF_PathDef`'s, at 64: a mask by its 1-based index, 0 none.
        PATH => f.i32(64).filter(|m| *m > 0).unwrap_or(0),
        _ => 0,
    };
    let (kind, default) = match f.u8(15)? {
        LAYER => (ParamKind::Layer, None),
        SLIDER => {
            let int = |at: usize| f.i32(at).map(f64::from);
            (
                ParamKind::Slider {
                    valid_min: int(124)?,
                    valid_max: int(128)?,
                    slider_min: int(132)?,
                    slider_max: int(136)?,
                    precision: 0,
                    integer: true,
                    display: "none".to_owned(),
                },
                Some(Value::Int(i64::from(f.i32(140)?))),
            )
        }
        FIX_SLIDER => (
            ParamKind::Slider {
                valid_min: fixed(124)?,
                valid_max: fixed(128)?,
                slider_min: fixed(132)?,
                slider_max: fixed(136)?,
                precision: f.u16(144)?.min(u16::from(u8::MAX)) as u8,
                integer: false,
                // AE shows a fixed slider's percent as its share of the valid
                // range.
                display: match display(146).as_str() {
                    "percent" => "fraction".to_owned(),
                    other => other.to_owned(),
                },
            },
            Some(Value::Float(fixed(140)?)),
        ),
        FLOAT_SLIDER => {
            let float = |at: usize| f.f32(at).map(f64::from);
            (
                ParamKind::Slider {
                    valid_min: float(104)?,
                    valid_max: float(108)?,
                    slider_min: float(112)?,
                    slider_max: float(116)?,
                    precision: f.u16(124)?.min(u16::from(u8::MAX)) as u8,
                    integer: false,
                    display: display(126),
                },
                Some(Value::Float(float(120)?)),
            )
        }
        ANGLE => (ParamKind::Angle, Some(Value::Float(fixed(60)?))),
        CHECKBOX => (ParamKind::Checkbox, Some(Value::Bool(f.u8(60)? != 0))),
        COLOR => {
            let [a, r, g, b] = f.u32(60)?.to_be_bytes();
            let c = |v: u8| f64::from(v) / 255.0;
            (
                ParamKind::Color,
                Some(Value::Color([c(r), c(g), c(b), c(a)])),
            )
        }
        // Defaults are percentages of the layer's size.
        POINT => {
            relative = true;
            (
                ParamKind::Point,
                Some(Value::Vec2([fixed(68)? / 100.0, fixed(72)? / 100.0])),
            )
        }
        POINT_3D => {
            relative = true;
            let p = |at: usize| f.f64(at).map(|v| v / 100.0);
            (
                ParamKind::Point3d,
                Some(Value::Vec3([p(80)?, p(88)?, p(96)?])),
            )
        }
        POPUP => {
            let mut options: Vec<String> = pdnm
                .unwrap_or_default()
                .split('|')
                .map(str::to_owned)
                .collect();
            let count = usize::from(f.u16(60)?);
            if count > 0 {
                options.resize(count, String::new());
            }
            let default = i64::from(f.u16(62)?).clamp(1, options.len().max(1) as i64);
            (ParamKind::Popup { options }, Some(Value::Int(default)))
        }
        ARBITRARY => (ParamKind::ArbitraryData, None),
        PATH => (ParamKind::Path, None),
        GROUP_START => (ParamKind::GroupStart, None),
        GROUP_END => (ParamKind::GroupEnd, None),
        BUTTON => (ParamKind::Button, None),
        // No data (AE's own controls), unknown kinds.
        _ => return None,
    };
    let mut name = f.cstr(16, 32);
    let nameless = name.trim().is_empty() && matches!(kind, ParamKind::Checkbox);
    if (name.is_empty() || nameless) && !matches!(kind, ParamKind::Popup { .. }) {
        // A checkbox or button named by its caption.
        name = pdnm.unwrap_or_default().to_owned();
    }
    let nameless = nameless && !name.is_empty();
    let still = flags & CANNOT_TIME_VARY != 0;
    let slider = matches!(kind, ParamKind::Slider { .. });
    Some(EffectParamDef {
        id,
        name,
        match_name: Some(mn.to_owned()),
        kind,
        default,
        flags: ParamFlags {
            hidden: ui & PUI_INVISIBLE != 0,
            disabled: ui & PUI_DISABLED != 0,
            supervise: flags & SUPERVISE != 0,
            cannot_animate: still,
            cannot_time_vary: still,
            // AE starts a slider closed whatever the flag.
            collapsed: flags & COLLAPSE_TWIRLY != 0 || slider,
            custom_ui: ui & PUI_CONTROL != 0,
            relative_default: relative,
            reference_point_default: false,
            // Written back as AE wrote it.
            ae_type: f.u8(15),
            default_ref,
            former_id: None,
            nameless,
        },
    })
}

/// RIFX chunks built by hand for tests.
#[cfg(test)]
pub(super) mod build {
    /// A leaf chunk (padded to an even length, as AE writes them).
    pub fn leaf(id: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(data);
        if data.len() % 2 == 1 {
            out.push(0);
        }
        out
    }

    /// A `LIST` of type `ty`.
    pub fn list(ty: &[u8; 4], children: &[Vec<u8>]) -> Vec<u8> {
        let mut body = ty.to_vec();
        for c in children {
            body.extend_from_slice(c);
        }
        leaf(b"LIST", &body)
    }

    /// A NUL-terminated string leaf (`tdmn`).
    pub fn cstr(id: &[u8; 4], s: &str) -> Vec<u8> {
        let mut data = s.as_bytes().to_vec();
        data.push(0);
        leaf(id, &data)
    }

    /// A leaf holding a `Utf8` chunk (`fnam`, `tdsn`, `pdnm`).
    pub fn utf8_in(id: &[u8; 4], s: &str) -> Vec<u8> {
        leaf(id, &leaf(b"Utf8", s.as_bytes()))
    }

    /// A `pard` of kind `kind` named `name`; `fields` sets the kind's own
    /// bytes.
    pub fn pard(kind: u8, name: &str, ui: u32, flags: u32, fields: &[(usize, &[u8])]) -> Vec<u8> {
        let mut data = vec![0u8; 160];
        data[4..8].copy_from_slice(&ui.to_be_bytes());
        data[15] = kind;
        data[16..16 + name.len()].copy_from_slice(name.as_bytes());
        data[48..52].copy_from_slice(&flags.to_be_bytes());
        for (at, bytes) in fields {
            data[*at..*at + bytes.len()].copy_from_slice(bytes);
        }
        leaf(b"pard", &data)
    }

    pub fn fixed(v: f64) -> [u8; 4] {
        ((v * 65536.0) as i32).to_be_bytes()
    }

    /// A pseudo effect's `sspc` definition: a popup (A|B|C, default B), a
    /// float slider, a checkbox named by its caption and a point.
    pub fn sspc(match_name: &str, name: &str, values: &[Vec<u8>]) -> Vec<u8> {
        let mn = |n: u32| format!("{match_name}-{n:04}");
        let part = list(
            b"parT",
            &[
                leaf(b"parn", &5u32.to_be_bytes()),
                cstr(b"tdmn", &mn(0)),
                pard(0, "", 0, 0, &[]),
                cstr(b"tdmn", &mn(1)),
                pard(
                    7,
                    "",
                    0,
                    0,
                    &[(60, &3u16.to_be_bytes()), (62, &2u16.to_be_bytes())],
                ),
                utf8_in(b"pdnm", "Low|Mid|High"),
                cstr(b"tdmn", &mn(2)),
                pard(
                    10,
                    "Amount",
                    0,
                    1 << 1,
                    &[
                        (104, &(-10.0f32).to_be_bytes()),
                        (108, &200.0f32.to_be_bytes()),
                        (112, &0.0f32.to_be_bytes()),
                        (116, &100.0f32.to_be_bytes()),
                        (120, &25.0f32.to_be_bytes()),
                        (124, &2u16.to_be_bytes()),
                        (126, &1u16.to_be_bytes()),
                    ],
                ),
                cstr(b"tdmn", &mn(3)),
                pard(4, "", 1 << 9, 0, &[(60, &[1])]),
                utf8_in(b"pdnm", "Glow"),
                cstr(b"tdmn", &mn(4)),
                pard(6, "Center", 0, 0, &[(68, &fixed(50.0)), (72, &fixed(25.0))]),
            ],
        );
        let mut children = vec![utf8_in(b"fnam", name), part];
        if !values.is_empty() {
            children.push(list(b"tdgp", values));
        }
        list(b"sspc", &children)
    }
}

#[cfg(test)]
mod tests {
    use bae_model::{ParamKind, Value};

    use super::build::*;
    use super::*;
    use crate::aep::parse_chunks;

    fn parsed(bytes: &[u8]) -> Vec<Chunk<'_>> {
        parse_chunks(bytes, 0).unwrap()
    }

    #[test]
    fn a_pseudo_effects_definition_reads_like_aes() {
        let bytes = sspc("Pseudo/abc", "My Controls", &[]);
        let root = parsed(&bytes);
        let def = definition("Pseudo/abc", &root[0]).unwrap();
        assert_eq!(def.name, "My Controls");
        // Parameter 0 (the effect's layer) is not a parameter.
        let ids: Vec<u32> = def.params.iter().map(|p| p.id).collect();
        assert_eq!(ids, [1, 2, 3, 4]);
        let [popup, slider, checkbox, point] = def.params.as_slice() else {
            unreachable!()
        };
        assert_eq!(
            popup.kind,
            ParamKind::Popup {
                options: vec!["Low".into(), "Mid".into(), "High".into()]
            }
        );
        assert_eq!(popup.default, Some(Value::Int(2)));
        assert_eq!(popup.match_name.as_deref(), Some("Pseudo/abc-0001"));
        let ParamKind::Slider {
            valid_min,
            valid_max,
            slider_max,
            precision,
            integer,
            display,
            ..
        } = &slider.kind
        else {
            panic!("{:?}", slider.kind)
        };
        assert_eq!(
            (*valid_min, *valid_max, *slider_max, *precision, *integer),
            (-10.0, 200.0, 100.0, 2, false)
        );
        assert_eq!(display, "percent");
        assert_eq!(slider.name, "Amount");
        assert_eq!(slider.default, Some(Value::Float(25.0)));
        assert!(slider.flags.cannot_time_vary);
        // Named by its caption; hidden.
        assert_eq!(checkbox.name, "Glow");
        assert!(checkbox.flags.nameless);
        assert_eq!(checkbox.default, Some(Value::Bool(true)));
        assert!(checkbox.flags.hidden);
        // A fraction of the layer's size.
        assert_eq!(point.default, Some(Value::Vec2([0.5, 0.25])));
        assert!(point.flags.relative_default);
    }

    /// A Chinese Windows has the names in GBK (AE 2025, a localised rig), a Mac in UTF-8: the
    /// expressions of a project call the parameters by them.
    #[test]
    fn names_are_read_in_the_characters_they_were_written_in() {
        let slider = |name: &[u8]| {
            let mut data = pard(10, "", 0, 0, &[(120, &1f32.to_be_bytes())]);
            data[8 + 16..8 + 16 + name.len()].copy_from_slice(name);
            data
        };
        let names = |of: &[&[u8]]| {
            let mut part = vec![leaf(b"parn", &(of.len() as u32).to_be_bytes())];
            for (i, name) in of.iter().enumerate() {
                part.push(cstr(b"tdmn", &format!("Pseudo/sway-{:04}", i + 1)));
                part.push(slider(name));
            }
            let bytes = list(b"sspc", &[utf8_in(b"fnam", "Sway"), list(b"parT", &part)]);
            let def = definition("Pseudo/sway", &parsed(&bytes)[0]).unwrap();
            let names = def.params.into_iter().map(|p| p.name);
            names.collect::<Vec<_>>()
        };
        // 旋转(全部), and 摇, whose two bytes alone are a UTF-8 character too.
        let turn = b"\xd0\xfd\xd7\xaa(\xc8\xab\xb2\xbf)";
        assert_eq!(names(&[turn, b"\xd2\xa1", b"X"]), ["旋转(全部)", "摇", "X"]);
        assert_eq!(
            names(&["旋转(全部)".as_bytes(), "摇".as_bytes()]),
            ["旋转(全部)", "摇"]
        );
        // Ten characters and a third of one: the field is full.
        let long = &"风循环周期风循环周期风循".as_bytes()[..NAME];
        assert_eq!(names(&[long]).len(), 1);
        assert!(is_utf8(long));
        assert_eq!(names(&[b"\xe9t\xe9"]), ["été"]);
        let mut cut = b"\xc8\xab".repeat(15);
        cut.push(0xb2);
        assert_eq!(names(&[&cut]), ["全".repeat(15)]);
    }

    #[test]
    fn projects_carry_pseudo_definitions_once_each() {
        let efdf = |mn: &str| list(b"EfDf", &[cstr(b"tdmn", mn), sspc(mn, "X", &[])]);
        let bytes = list(
            b"Fold",
            &[list(
                b"EfdG",
                &[
                    efdf("Pseudo/one"),
                    efdf("ADBE Gaussian Blur 2"),
                    efdf("Pseudo/two"),
                ],
            )],
        );
        let root = parsed(&bytes);
        let defs = project_definitions(&root);
        let mut names: Vec<&str> = defs.keys().map(String::as_str).collect();
        names.sort_unstable();
        // AE's own effects are BAE's to define.
        assert_eq!(names, ["Pseudo/one", "Pseudo/two"]);
        assert_eq!(defs["Pseudo/two"].params.len(), 4);
        assert!(project_definitions(&[]).is_empty());
    }

    #[test]
    fn short_or_unknown_pards_are_skipped() {
        assert!(param("X-0001", &[0; 10], None).is_none());
        let unknown = pard(99, "Odd", 0, 0, &[]);
        let root = parsed(&unknown);
        assert!(param("X-0001", root[0].data, None).is_none());
        let slider = pard(10, "S", 0, 0, &[]);
        let root = parsed(&slider);
        assert!(param("X-0000", root[0].data, None).is_none());
        assert!(param("no id", root[0].data, None).is_none());
        assert!(param("X-0003", root[0].data, None).is_some());
    }

    #[test]
    fn a_parameter_without_a_stream_is_at_its_default() {
        // As AE 26 writes them: Stroke's Path picks mask 1, Smear's Source
        // Mask 2, Liquify's Freeze Area Mask none; a layer parameter is the
        // effect's own layer or none; numbers, colors, points.
        let index = |i: u32| i.to_be_bytes();
        let own = u32::MAX.to_be_bytes();
        let effect = |mn: &str, params: &[Vec<u8>]| {
            let mut part = Vec::new();
            for (i, p) in params.iter().enumerate() {
                part.push(cstr(b"tdmn", &format!("{mn}-{:04}", i + 1)));
                part.push(p.clone());
            }
            list(
                b"EfDf",
                &[
                    cstr(b"tdmn", mn),
                    list(b"sspc", &[utf8_in(b"fnam", mn), list(b"parT", &part)]),
                ],
            )
        };
        let bytes = list(
            b"EfdG",
            &[
                effect(
                    "Stroke",
                    &[pard(
                        PATH,
                        "Path",
                        0,
                        2,
                        &[(56, &index(3)), (64, &index(1))],
                    )],
                ),
                effect("Liquify", &[pard(PATH, "Freeze", 0, 2, &[])]),
                effect(
                    "Mixed",
                    &[
                        pard(LAYER, "Map", 0, 2, &[(128, &own)]),
                        pard(LAYER, "Matte", 0, 2, &[(128, &index(0))]),
                        pard(ANGLE, "Angle", 0, 0, &[(60, &fixed(30.0))]),
                        pard(CHECKBOX, "On", 0, 0, &[(60, &[1])]),
                        pard(
                            POPUP,
                            "Menu",
                            0,
                            0,
                            &[(56, &index(3)), (60, &[0, 3]), (62, &[0, 2])],
                        ),
                        pard(COLOR, "Color", 0, 0, &[(60, &[255, 255, 0, 51])]),
                        pard(POINT, "At", 0, 0, &[(68, &fixed(50.0)), (72, &fixed(25.0))]),
                        pard(GROUP_START, "Group", 0, 0, &[]),
                        pard(BUTTON, "Go", 0, 0, &[]),
                    ],
                ),
            ],
        );
        let mut out = HashMap::new();
        unset(&parsed(&bytes), &mut out);
        assert_eq!(out["Stroke"], [("Stroke-0001".to_owned(), Unset::Mask(1))]);
        assert_eq!(out["Liquify"], []);
        let number = |v: f64| Unset::Value(Value::Float(v));
        assert_eq!(
            out["Mixed"],
            [
                ("Mixed-0001".to_owned(), Unset::OwnLayer),
                ("Mixed-0003".to_owned(), number(30.0)),
                ("Mixed-0004".to_owned(), number(1.0)),
                ("Mixed-0005".to_owned(), number(2.0)),
                (
                    "Mixed-0006".to_owned(),
                    Unset::Value(Value::Color([1.0, 0.0, 0.2, 1.0]))
                ),
                ("Mixed-0007".to_owned(), Unset::Point(vec![0.5, 0.25])),
            ]
        );
    }
}
