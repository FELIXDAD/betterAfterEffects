//! Preset files read as what `effect.apply_preset` applies: AE's `.ffx`
//! (built here by hand: never AE's own presets) and BAE's JSON.

use std::sync::Arc;

use bae_model::{EffectDef, Value};
use bae_motion::preset::read_preset;

fn leaf(id: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
    out
}

fn list(ty: &[u8; 4], children: &[Vec<u8>]) -> Vec<u8> {
    let mut body = ty.to_vec();
    children.iter().for_each(|c| body.extend_from_slice(c));
    leaf(b"LIST", &body)
}

fn cstr(id: &[u8; 4], s: &str) -> Vec<u8> {
    let mut data = s.as_bytes().to_vec();
    data.push(0);
    leaf(id, &data)
}

fn utf8_in(id: &[u8; 4], s: &str) -> Vec<u8> {
    leaf(id, &leaf(b"Utf8", s.as_bytes()))
}

/// A one-dimensional property with `value`.
fn tdbs(value: f64) -> Vec<u8> {
    let mut tdb4 = vec![0u8; 124];
    tdb4[2..4].copy_from_slice(&1u16.to_be_bytes());
    list(
        b"tdbs",
        &[leaf(b"tdb4", &tdb4), leaf(b"cdat", &value.to_be_bytes())],
    )
}

/// An effect (`sspc`) whose parameter 1 is a popup `A|B|C` set to `value`.
fn effect(match_name: &str, value: f64) -> Vec<u8> {
    let mut pard = vec![0u8; 160];
    pard[15] = 7;
    pard[60..62].copy_from_slice(&3u16.to_be_bytes());
    pard[62..64].copy_from_slice(&1u16.to_be_bytes());
    let param = format!("{match_name}-0001");
    list(
        b"sspc",
        &[
            utf8_in(b"fnam", "Switch"),
            list(
                b"parT",
                &[
                    cstr(b"tdmn", &param),
                    leaf(b"pard", &pard),
                    utf8_in(b"pdnm", "A|B|C"),
                ],
            ),
            list(
                b"tdgp",
                &[
                    cstr(b"tdmn", &param),
                    tdbs(value),
                    cstr(b"tdmn", "ADBE Group End"),
                ],
            ),
        ],
    )
}

fn ffx(targets: &[(&[&str], &str)], parts: &[Vec<u8>]) -> Vec<u8> {
    let tdsp = |path: &[&str]| {
        let items: Vec<_> = path
            .iter()
            .map(|m| list(b"tdsi", &[cstr(b"tdmn", m)]))
            .collect();
        list(b"tdsp", &items)
    };
    let mut body = vec![leaf(b"beso", &[0; 20])];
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

#[test]
fn ae_presets_type_their_values_and_leave_out_what_bae_lacks() {
    let bytes = ffx(
        &[
            (&["ADBE Effect Parade", "Pseudo/switch"], "Switch"),
            (&["ADBE Effect Parade", "ADBE Not In BAE"], "Mystery"),
            (&["ADBE Transform Group", "ADBE Rotate Z"], "Rotation"),
        ],
        &[
            effect("Pseudo/switch", 3.0),
            effect("ADBE Not In BAE", 2.0),
            tdbs(15.0),
        ],
    );
    let none = |_: &str| -> Option<Arc<EffectDef>> { None };
    let preset = read_preset(&bytes, &none).unwrap();
    let [switch] = preset.effects.as_slice() else {
        panic!("{preset:?}")
    };
    // The popup's number as BAE's popup value; the definition kept.
    assert_eq!(switch.values["param:0001"], Value::Int(3));
    assert_eq!(switch.definition.as_ref().unwrap().params.len(), 1);
    assert!(switch.relative_points);
    assert_eq!(preset.skipped, ["Mystery"]);
    let [rotation] = preset.properties.as_slice() else {
        panic!("{preset:?}")
    };
    assert_eq!(rotation.attr, "transform:rotation");
    assert_eq!(rotation.value, Some(Value::Float(15.0)));
}

#[test]
fn bae_presets_read_and_other_files_do_not() {
    let none = |_: &str| -> Option<Arc<EffectDef>> { None };
    let json = br#"{"format":"bae-animation-preset","version":1,"effects":[{"match_name":"X","values":{}}]}"#;
    assert_eq!(read_preset(json, &none).unwrap().effects.len(), 1);
    assert!(read_preset(br#"{"format":"other"}"#, &none).is_err());
    assert!(read_preset(b"RIFX\0\0\0\x04FaFX", &none).is_err());
    assert!(read_preset(b"", &none).is_err());
}

#[test]
fn ae_presets_turn_layer_styles_on_with_their_values() {
    let shadow = list(
        b"tdgp",
        &[
            cstr(b"tdmn", "dropShadow/mode2"),
            tdbs(2.0),
            cstr(b"tdmn", "dropShadow/opacity"),
            tdbs(25.0),
            cstr(b"tdmn", "dropShadow/useGlobalAngle"),
            tdbs(0.0),
            cstr(b"tdmn", "ADBE Group End"),
        ],
    );
    let pattern = list(b"tdgp", &[cstr(b"tdmn", "ADBE Group End")]);
    let bytes = ffx(
        &[
            (&["ADBE Layer Styles", "dropShadow/enabled"], "Drop Shadow"),
            (
                &["ADBE Layer Styles", "patternFill/enabled"],
                "Pattern Overlay",
            ),
        ],
        &[shadow, pattern],
    );
    let none = |_: &str| -> Option<Arc<EffectDef>> { None };
    let preset = read_preset(&bytes, &none).unwrap();
    let [style] = preset.styles.as_slice() else {
        panic!("{preset:?}")
    };
    assert_eq!(style.style, "dropShadow");
    // Menus as numbers, switches as booleans, as the styles keep them.
    assert_eq!(
        style.values,
        [
            ("param:0101".to_owned(), Value::Int(2)),
            ("param:0103".to_owned(), Value::Float(25.0)),
            ("param:0104".to_owned(), Value::Bool(false)),
        ]
        .into_iter()
        .collect()
    );
    // BAE has no Pattern Overlay.
    assert_eq!(preset.skipped, ["Pattern Overlay"]);
}

#[test]
fn ae_presets_bring_text_animators_with_bae_attributes() {
    let animator = list(
        b"tdgp",
        &[
            cstr(b"tdmn", "ADBE Text Animator Properties"),
            list(
                b"tdgp",
                &[
                    cstr(b"tdmn", "ADBE Text Opacity"),
                    tdbs(0.0),
                    cstr(b"tdmn", "ADBE Group End"),
                ],
            ),
            cstr(b"tdmn", "ADBE Text Selectors"),
            list(
                b"tdgp",
                &[
                    cstr(b"tdmn", "ADBE Text Selector"),
                    list(
                        b"tdgp",
                        &[
                            cstr(b"tdmn", "ADBE Text Percent End"),
                            tdbs(50.0),
                            cstr(b"tdmn", "ADBE Group End"),
                        ],
                    ),
                    cstr(b"tdmn", "ADBE Group End"),
                ],
            ),
            cstr(b"tdmn", "ADBE Group End"),
        ],
    );
    let bytes = ffx(
        &[(
            &[
                "ADBE Text Properties",
                "ADBE Text Animators",
                "ADBE Text Animator",
            ],
            "Fade Up",
        )],
        &[animator],
    );
    let none = |_: &str| -> Option<Arc<EffectDef>> { None };
    let preset = read_preset(&bytes, &none).unwrap();
    assert!(preset.skipped.is_empty(), "{:?}", preset.skipped);
    let [content] = preset.contents.as_slice() else {
        panic!("{preset:?}")
    };
    assert_eq!(content.container, "animators");
    let value =
        |t: &bae_model::PrimTree, a: &str| t.spec.attrs.get(a).and_then(|s| s.value.clone());
    assert_eq!(
        value(&content.tree, "animator:opacity"),
        Some(Value::Float(0.0))
    );
    let selector = &content.tree.children[0].children[0];
    assert_eq!(value(selector, "end"), Some(Value::Float(50.0)));
}
