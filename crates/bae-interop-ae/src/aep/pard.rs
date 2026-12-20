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

use std::collections::HashMap;

use bae_model::{EffectDef, EffectParamDef, ParamFlags, ParamKind, Value};

use super::{Chunk, Fields, nested_utf8};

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

/// The definition of effect `match_name` in `sspc`: its name (`fnam`) and
/// parameters (`parT`).
pub(super) fn definition(match_name: &str, sspc: &Chunk<'_>) -> Option<EffectDef> {
    let part = sspc.list_child(b"parT")?;
    let name = sspc
        .child(b"fnam")
        .map(|f| text(f.data))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| match_name.to_owned());
    // matchName, `pard`, `pdnm` per parameter.
    type Entry<'d> = (String, Option<&'d [u8]>, Option<String>);
    let mut entries: Vec<Entry<'_>> = Vec::new();
    for c in &part.children {
        if c.is(b"tdmn") {
            entries.push((Fields(c.data).cstr(0, c.data.len()), None, None));
        } else if let Some(last) = entries.last_mut() {
            if c.is(b"pard") {
                last.1 = Some(c.data);
            } else if c.is(b"pdnm") {
                last.2 = Some(text(c.data));
            }
        }
    }
    let params: Vec<EffectParamDef> = entries
        .into_iter()
        .filter_map(|(mn, pard, pdnm)| param(&mn, pard?, pdnm.as_deref()))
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

/// A name chunk's text: `Utf8` + length + bytes, or (older files) a
/// NUL-terminated string.
pub(super) fn text(data: &[u8]) -> String {
    nested_utf8(data).unwrap_or_else(|| Fields(data).cstr(0, data.len()))
}

/// Parameter `mn` (`<effect>-NNNN`; 0, the effect's own layer, is none).
pub(super) fn param(mn: &str, pard: &[u8], pdnm: Option<&str>) -> Option<EffectParamDef> {
    let id: u32 = mn.rsplit_once('-')?.1.parse().ok().filter(|id| *id > 0)?;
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
    if name.is_empty() && !matches!(kind, ParamKind::Popup { .. }) {
        // A checkbox or button named by its caption.
        name = pdnm.unwrap_or_default().to_owned();
    }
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
        assert_eq!(checkbox.default, Some(Value::Bool(true)));
        assert!(checkbox.flags.hidden);
        // A fraction of the layer's size.
        assert_eq!(point.default, Some(Value::Vec2([0.5, 0.25])));
        assert!(point.flags.relative_default);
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
}
