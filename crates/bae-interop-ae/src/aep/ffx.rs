//! AE animation presets (`.ffx`, RIFX `FaFX`). After a header (`beso`: the
//! time base at 12 and the frame rate, 16.16, at 16) a preset lists where
//! its parts go, as matchName paths from the layer (`tdsp`, each followed by
//! the part's name, `tdsn`) up to an end sentinel, then the parts in the same
//! order: an effect (`sspc`: definition and values, as in projects), a
//! property (`tdbs`), a group (`tdgp`; a mask's is preceded by `mkif`) or
//! text (`btds` + `btgu`).
//!
//! Read so far: effects (values, keys, expressions; pseudo effects with
//! their definitions), the layer's own properties BAE has (Transform …) and
//! Photoshop layer styles (their static values). Everything else is listed
//! in [`Ffx::skipped`].

use std::collections::{BTreeMap, HashMap};

use bae_model::layer_styles::{self, Control};
use bae_model::{AttrSpec, EffectDef, Value};

use super::{
    Chunk, Clock, Effects, Fields, LayerFlags, LayerInfo, PERCENT_AS_FRACTION, ReportItem, items,
    param_types, pard, parse_chunks, raw_prop,
};
use crate::Error;
use crate::names::Segment;

/// What a preset adds to a layer.
#[derive(Clone, Debug, Default)]
pub struct Ffx {
    pub effects: Vec<FfxEffect>,
    pub properties: Vec<FfxProperty>,
    pub styles: Vec<FfxStyle>,
    /// Parts not read yet, by their names in the preset.
    pub skipped: Vec<String>,
}

/// An effect of a preset.
#[derive(Clone, Debug)]
pub struct FfxEffect {
    pub match_name: String,
    /// The instance's name (the effect's, or what it was renamed to).
    pub name: String,
    /// A pseudo effect's own definition.
    pub definition: Option<EffectDef>,
    /// Parameter values, keys and expressions (`param:NNNN`), as AE keeps
    /// them: points are fractions of the layer's size, checkboxes and
    /// popups numbers; key times from the preset's start.
    pub params: BTreeMap<String, AttrSpec>,
}

/// A layer property of a preset, as the BAE attribute it maps to.
#[derive(Clone, Debug)]
pub struct FfxProperty {
    /// AE's matchNames from the layer down.
    pub path: Vec<String>,
    /// The BAE attribute of a layer.
    pub attr: String,
    pub spec: AttrSpec,
}

/// A Photoshop layer style of a preset (Layer Styles ▸ Drop Shadow …): it
/// turns the style on, with the static values the preset stores.
#[derive(Clone, Debug, PartialEq)]
pub struct FfxStyle {
    /// `dropShadow` … ([`layer_styles::GROUPS`]).
    pub token: String,
    /// `param:<id>` → value.
    pub values: BTreeMap<String, Value>,
}

/// Whether `bytes` look like an `.ffx` preset.
pub fn is_ffx(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[..4] == b"RIFX" && &bytes[8..12] == b"FaFX"
}

/// Reads an `.ffx` preset.
pub fn read_ffx(bytes: &[u8]) -> Result<Ffx, Error> {
    let error = |what: &str| Error::Format(format!(".ffx: {what}"));
    if !is_ffx(bytes) {
        return Err(error("not an After Effects preset (no RIFX/FaFX header)"));
    }
    let len = u32::from_be_bytes(bytes[4..8].try_into().expect("4 bytes")) as usize;
    let body = bytes
        .get(12..(8 + len).min(bytes.len()))
        .ok_or_else(|| error("truncated"))?;
    let root = parse_chunks(body, 0)?;
    let besc = root
        .iter()
        .find(|c| c.is_list(b"besc"))
        .ok_or_else(|| error("no preset body (besc)"))?;
    let clock = besc
        .child(b"beso")
        .map(|b| {
            let f = Fields(b.data);
            Clock {
                base: f64::from(f.u32(12).filter(|b| *b != 0).unwrap_or(1)),
                fps: f.i32(16).map_or(30.0, |r| f64::from(r) / 65536.0).max(1.0),
            }
        })
        .unwrap_or(Clock {
            base: 1.0,
            fps: 30.0,
        });
    // The targets, then their parts in the same order.
    let mut targets: Vec<(Vec<String>, String)> = Vec::new();
    let mut parts: Vec<&Chunk<'_>> = Vec::new();
    let mut ended = false;
    for c in &besc.children {
        if c.is_list(b"tdsp") {
            let path: Vec<String> = c
                .children
                .iter()
                .filter(|s| s.is_list(b"tdsi"))
                .filter_map(|s| s.child(b"tdmn"))
                .map(|m| Fields(m.data).cstr(0, m.data.len()))
                .collect();
            if path
                .first()
                .is_some_and(|m| m == "ADBE End of path sentinel")
            {
                ended = true;
            } else if !ended {
                targets.push((path, String::new()));
            }
        } else if c.is(b"tdsn") && !ended {
            if let Some(t) = targets.last_mut() {
                t.1 = pard::text(c.data);
            }
        } else if ended && c.list.is_some() && !c.is_list(b"btgu") {
            // `btgu` belongs to the text before it; `mkif` (a leaf) to the
            // mask group after it.
            parts.push(c);
        }
    }
    let layer = LayerInfo {
        id: 0,
        name: String::new(),
        kind: "solid",
        source: None,
        parent: None,
        matte_layer: None,
        start: 0.0,
        in_point: 0.0,
        out_point: 0.0,
        stretch: 100.0,
        flags: LayerFlags::default(),
        blend: 2,
        dancing: false,
        matte: 0,
        quality: 2,
        label: 0,
        light: 0,
    };
    let mut out = Ffx::default();
    let mut report = Vec::new();
    for ((path, name), part) in targets.iter().zip(parts) {
        let shown = if name.is_empty() {
            path.join(" > ")
        } else {
            name.clone()
        };
        match (path.as_slice(), part.list.as_ref()) {
            ([parade, mn], Some(b"sspc")) if parade == "ADBE Effect Parade" => {
                let mut types = HashMap::new();
                param_types(std::slice::from_ref(part), &mut types);
                let definition = if pard::is_pseudo(mn) {
                    pard::definition(mn, part)
                } else {
                    None
                };
                let none = HashMap::new();
                let fx = Effects {
                    types: &types,
                    defs: &none,
                    layer_path: "",
                    size: [1.0; 3],
                    layer_ref: &|_| None,
                    masks: &[],
                    clock: &clock,
                    layer: &layer,
                };
                let tree = fx.effect(mn, part, &[], &mut report);
                let instance = tree
                    .spec
                    .attrs
                    .get("name")
                    .and_then(|a| a.value.as_ref())
                    .and_then(|v| v.as_str())
                    .map(str::to_owned);
                let params = tree
                    .spec
                    .attrs
                    .into_iter()
                    .filter(|(k, _)| k.starts_with("param:"))
                    .collect();
                out.effects.push(FfxEffect {
                    match_name: mn.clone(),
                    name: if name.is_empty() {
                        instance.unwrap_or_else(|| mn.clone())
                    } else {
                        name.clone()
                    },
                    definition,
                    params,
                });
            }
            (_, Some(b"tdbs")) if !path.is_empty() => {
                let mn = path.last().expect("not empty");
                let units = if PERCENT_AS_FRACTION.contains(&mn.as_str()) {
                    [100.0; 3]
                } else {
                    [1.0; 3]
                };
                let segments: Vec<Segment> = path
                    .iter()
                    .map(|m| Segment {
                        match_name: m.clone(),
                        occurrence: 1,
                    })
                    .collect();
                let mapped = crate::mapping::property("Layer", &segments).and_then(|m| {
                    let spec =
                        raw_prop(part).into_attr(mn, units, &clock, &layer, &mut report, "")?;
                    Some((m.attr, crate::import::convert(&spec, m.conv)?))
                });
                match mapped {
                    Some((attr, spec)) => out.properties.push(FfxProperty {
                        path: path.clone(),
                        attr: attr.to_owned(),
                        spec,
                    }),
                    None => out.skipped.push(shown),
                }
            }
            ([styles, group], Some(b"tdgp")) if styles == "ADBE Layer Styles" => {
                match style(group, part, &clock, &layer, &mut report) {
                    Some(style) => out.styles.push(style),
                    None => out.skipped.push(shown),
                }
            }
            _ => out.skipped.push(shown),
        }
    }
    Ok(out)
}

/// A style group (`dropShadow/enabled`) as BAE's style and its values; `None`
/// for one BAE does not have (Pattern Overlay) or with keys or expressions.
fn style(
    group: &str,
    part: &Chunk<'_>,
    clock: &Clock,
    layer: &LayerInfo,
    report: &mut Vec<ReportItem>,
) -> Option<FfxStyle> {
    let token = group.strip_suffix("/enabled")?;
    let style = layer_styles::group(token)?;
    let mut values = BTreeMap::new();
    for (mn, chunk) in items(part) {
        let Some(field) = style.fields.iter().find(|f| f.match_name == mn) else {
            continue;
        };
        if !chunk.is_list(b"tdbs") {
            continue;
        }
        let spec = raw_prop(chunk).into_attr(&mn, [1.0; 3], clock, layer, report, "")?;
        if !spec.keyframes.is_empty() || spec.expression.is_some() {
            return None;
        }
        let Some(value) = spec.value else {
            continue;
        };
        let typed = match (field.kind, value) {
            (Control::Switch(_), v) => Value::Bool(v.as_f64()? != 0.0),
            (Control::Menu(..), v) => Value::Int(v.as_f64()?.round() as i64),
            (Control::Number(..) | Control::Angle(_), v) => Value::Float(v.as_f64()?),
            (_, v) => v,
        };
        values.insert(bae_model::effect::param_attr(field.id), typed);
    }
    Some(FfxStyle {
        token: token.to_owned(),
        values,
    })
}

#[cfg(test)]
mod tests {
    use bae_model::Value;

    use super::super::pard::build::*;
    use super::*;

    /// An `.ffx` with the given targets (matchName paths and names) and
    /// parts.
    fn preset(targets: &[(&[&str], &str)], parts: &[Vec<u8>]) -> Vec<u8> {
        let tdsp = |path: &[&str]| {
            list(
                b"tdsp",
                &path
                    .iter()
                    .map(|m| list(b"tdsi", &[cstr(b"tdmn", m)]))
                    .collect::<Vec<_>>(),
            )
        };
        let mut beso = vec![0u8; 20];
        beso[12..16].copy_from_slice(&1u32.to_be_bytes());
        beso[16..20].copy_from_slice(&fixed(25.0));
        let mut body = vec![leaf(b"beso", &beso)];
        for (path, name) in targets {
            body.push(tdsp(path));
            body.push(utf8_in(b"tdsn", name));
        }
        body.push(tdsp(&["ADBE End of path sentinel"]));
        body.extend(parts.iter().cloned());
        let besc = list(b"besc", &body);
        let mut out = b"RIFX".to_vec();
        out.extend_from_slice(&((besc.len() + 4) as u32).to_be_bytes());
        out.extend_from_slice(b"FaFX");
        out.extend_from_slice(&besc);
        out
    }

    /// A one-dimensional property (`tdbs`) with a value and, optionally,
    /// an expression.
    fn tdbs(value: f64, expression: Option<&str>) -> Vec<u8> {
        let mut tdb4 = vec![0u8; 124];
        tdb4[2..4].copy_from_slice(&1u16.to_be_bytes());
        let mut children = vec![leaf(b"tdb4", &tdb4), leaf(b"cdat", &value.to_be_bytes())];
        if let Some(e) = expression {
            children.push(leaf(b"Utf8", e.as_bytes()));
        }
        list(b"tdbs", &children)
    }

    #[test]
    fn a_preset_brings_its_pseudo_effect_and_layer_properties() {
        let mn = "Pseudo/abc";
        let values = [
            cstr(b"tdmn", &format!("{mn}-0001")),
            tdbs(3.0, None),
            cstr(b"tdmn", &format!("{mn}-0002")),
            tdbs(40.0, Some("time * 10")),
            cstr(b"tdmn", "ADBE Group End"),
        ];
        let bytes = preset(
            &[
                (&["ADBE Effect Parade", mn], "Look"),
                (&["ADBE Transform Group", "ADBE Rotate Z"], "Rotation"),
                (&["ADBE Text Properties"], "Text"),
            ],
            &[
                sspc(mn, "My Controls", &values),
                tdbs(45.0, None),
                list(b"tdgp", &[]),
            ],
        );
        assert!(is_ffx(&bytes));
        let ffx = read_ffx(&bytes).unwrap();
        let [fx] = ffx.effects.as_slice() else {
            panic!("{ffx:?}")
        };
        assert_eq!(fx.match_name, mn);
        assert_eq!(fx.name, "Look");
        let def = fx.definition.as_ref().unwrap();
        assert_eq!(def.name, "My Controls");
        assert_eq!(def.params.len(), 4);
        // Values as AE keeps them: the popup a number.
        assert_eq!(fx.params["param:0001"].value, Some(Value::Float(3.0)));
        assert_eq!(fx.params["param:0002"].value, Some(Value::Float(40.0)));
        assert_eq!(
            fx.params["param:0002"]
                .expression
                .as_ref()
                .map(|e| e.source.as_str()),
            Some("time * 10")
        );
        let [rotation] = ffx.properties.as_slice() else {
            panic!("{ffx:?}")
        };
        assert_eq!(rotation.attr, "transform:rotation");
        assert_eq!(rotation.spec.value, Some(Value::Float(45.0)));
        assert_eq!(ffx.skipped, ["Text"]);
    }

    #[test]
    fn not_a_preset_is_an_error() {
        assert!(read_ffx(b"").is_err());
        assert!(read_ffx(b"RIFX\0\0\0\x04Egg!").is_err());
        // A header with no body.
        assert!(read_ffx(b"RIFX\0\0\0\x04FaFX").is_err());
        let truncated = b"RIFX\0\0\0\x20FaFXLIST\xff\xff\xff\xffbesc";
        assert!(read_ffx(truncated).is_err());
        // An empty preset adds nothing.
        let empty = preset(&[], &[]);
        let ffx = read_ffx(&empty).unwrap();
        assert!(ffx.effects.is_empty() && ffx.properties.is_empty() && ffx.skipped.is_empty());
    }
}
