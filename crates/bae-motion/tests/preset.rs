//! Preset files read as what `effect.apply_preset` applies: AE's `.ffx`
//! (built here by hand: never AE's own presets) and BAE's JSON.

use std::sync::Arc;

use bae_model::effect::{EffectParamDef, ParamKind};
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

/// A property with `value`, AE's flags (`tdsb`) and an expression.
fn tdbs_with(value: f64, flags: u32, expression: &str) -> Vec<u8> {
    let mut tdb4 = vec![0u8; 124];
    tdb4[2..4].copy_from_slice(&1u16.to_be_bytes());
    list(
        b"tdbs",
        &[
            leaf(b"tdsb", &flags.to_be_bytes()),
            leaf(b"tdb4", &tdb4),
            leaf(b"cdat", &value.to_be_bytes()),
            leaf(b"Utf8", expression.as_bytes()),
        ],
    )
}

/// A property with `value` and AE's flags (`tdsb`), no expression.
fn tdbs_flagged(value: f64, flags: u32) -> Vec<u8> {
    let mut tdb4 = vec![0u8; 124];
    tdb4[2..4].copy_from_slice(&1u16.to_be_bytes());
    list(
        b"tdbs",
        &[
            leaf(b"tdsb", &flags.to_be_bytes()),
            leaf(b"tdb4", &tdb4),
            leaf(b"cdat", &value.to_be_bytes()),
        ],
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

/// A pseudo effect whose parameter 1 is a point at `value`.
fn point_effect(match_name: &str, value: [f64; 2]) -> Vec<u8> {
    point_effect_with(match_name, value, None)
}

fn point_effect_with(match_name: &str, value: [f64; 2], expression: Option<&str>) -> Vec<u8> {
    let mut pard = vec![0u8; 160];
    pard[15] = 6;
    let param = format!("{match_name}-0001");
    let mut tdb4 = vec![0u8; 124];
    tdb4[2..4].copy_from_slice(&2u16.to_be_bytes());
    let cdat: Vec<u8> = [value[0], value[1]]
        .iter()
        .flat_map(|v| v.to_be_bytes())
        .collect();
    let mut property = vec![leaf(b"tdb4", &tdb4), leaf(b"cdat", &cdat)];
    if let Some(expression) = expression {
        property.push(leaf(b"Utf8", expression.as_bytes()));
    }
    list(
        b"sspc",
        &[
            utf8_in(b"fnam", "Where"),
            list(b"parT", &[cstr(b"tdmn", &param), leaf(b"pard", &pard)]),
            list(
                b"tdgp",
                &[
                    cstr(b"tdmn", &param),
                    list(b"tdbs", &property),
                    cstr(b"tdmn", "ADBE Group End"),
                ],
            ),
        ],
    )
}

fn ffx(targets: &[(&[&str], &str)], parts: &[Vec<u8>]) -> Vec<u8> {
    ffx_saved_at(targets, parts, [1920, 1080])
}

/// A preset saved from a layer of `size`.
fn ffx_saved_at(targets: &[(&[&str], &str)], parts: &[Vec<u8>], size: [u16; 2]) -> Vec<u8> {
    ffx_saved_in(targets, parts, size, [1.0; 2])
}

/// A preset saved from a layer of `size`, with the pixel aspect ratios of the
/// layer and its comp.
fn ffx_saved_in(
    targets: &[(&[&str], &str)],
    parts: &[Vec<u8>],
    size: [u16; 2],
    aspect: [f64; 2],
) -> Vec<u8> {
    let tdsp = |path: &[&str]| {
        let items: Vec<_> = path
            .iter()
            .map(|m| list(b"tdsi", &[cstr(b"tdmn", m)]))
            .collect();
        list(b"tdsp", &items)
    };
    let mut beso = vec![0u8; 56];
    beso[28..30].copy_from_slice(&size[0].to_be_bytes());
    beso[30..32].copy_from_slice(&size[1].to_be_bytes());
    beso[32..40].copy_from_slice(&aspect[0].to_be_bytes());
    beso[40..48].copy_from_slice(&aspect[1].to_be_bytes());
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
    assert_eq!(preset.skipped, ["Mystery"]);
    let [rotation] = preset.properties.as_slice() else {
        panic!("{preset:?}")
    };
    assert_eq!(rotation.attr, "transform:rotation");
    assert_eq!(rotation.value, Some(Value::Float(15.0)));
}

/// Another instance of an effect: AE writes the parameter table once.
fn effect_again(match_name: &str, value: f64) -> Vec<u8> {
    let param = format!("{match_name}-0001");
    list(
        b"sspc",
        &[
            utf8_in(b"fnam", "Switch"),
            list(b"parT", &[]),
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

#[test]
fn ae_presets_type_every_instance_of_an_effect_and_drop_name_marks() {
    let bytes = ffx(
        &[
            (&["ADBE Effect Parade", "Pseudo/switch"], "\tSwitch"),
            (&["ADBE Effect Parade", "Pseudo/switch"], "\tSwitch 2"),
        ],
        &[
            effect("Pseudo/switch", 3.0),
            effect_again("Pseudo/switch", 2.0),
        ],
    );
    let none = |_: &str| -> Option<Arc<EffectDef>> { None };
    let preset = read_preset(&bytes, &none).unwrap();
    let [first, second] = preset.effects.as_slice() else {
        panic!("{preset:?}")
    };
    // A leading tab marks the preset's own names; AE drops it.
    // One nobody renamed is named as any new one.
    assert_eq!(first.name, None);
    assert_eq!(second.name.as_deref(), Some("Switch 2"));
    assert_eq!(second.values["param:0001"], Value::Int(2));
    assert_eq!(second.definition, first.definition);
}

/// AE keeps effect points as fractions of the layer the preset was saved
/// from and applies them at that size, whatever the layer (AE 26.2.1).
#[test]
fn ae_preset_points_are_pixels_of_the_layer_they_were_saved_from() {
    let bytes = ffx_saved_at(
        &[(&["ADBE Effect Parade", "Pseudo/where"], "Where")],
        &[point_effect("Pseudo/where", [0.5, 0.25])],
        [720, 486],
    );
    let none = |_: &str| -> Option<Arc<EffectDef>> { None };
    let preset = read_preset(&bytes, &none).unwrap();
    assert_eq!(
        preset.effects[0].values["param:0001"],
        Value::Vec2([360.0, 121.5])
    );
}

/// Levels and Hue/Saturation keep their settings in custom data, which a
/// preset has too: AE's own Invert Alpha, Magma and 24 others did nothing.
#[test]
fn ae_presets_bring_the_settings_of_levels() {
    const LEVELS: &str = "ADBE Easy Levels2";
    let id = |n: u32| format!("{LEVELS}-{n:04}");
    let pard = |kind: u8| {
        let mut pard = vec![0u8; 160];
        pard[15] = kind;
        leaf(b"pard", &pard)
    };
    // Alpha's output black and white swapped.
    let mut settings = [[0.0f32, 1.0, 1.0, 0.0, 1.0]; 5];
    settings[4] = [0.0, 1.0, 1.0, 1.0, 0.0];
    let mut data = vec![0, 0x0f, 0x10, 0xa7, 0, 0, 0, 1];
    data.extend(settings.iter().flatten().flat_map(|v| v.to_be_bytes()));
    let effect = list(
        b"sspc",
        &[
            utf8_in(b"fnam", "Levels"),
            list(
                b"parT",
                &[
                    cstr(b"tdmn", &id(1)),
                    pard(7),
                    cstr(b"tdmn", &id(2)),
                    pard(11),
                    cstr(b"tdmn", &id(6)),
                    pard(10),
                ],
            ),
            list(
                b"tdgp",
                &[
                    cstr(b"tdmn", &id(1)),
                    tdbs(5.0),
                    cstr(b"tdmn", &id(2)),
                    tdbs(0.0),
                    list(b"aRbs", &[leaf(b"aRbp", &data)]),
                    cstr(b"tdmn", &id(6)),
                    tdbs(0.0),
                    cstr(b"tdmn", "ADBE Group End"),
                ],
            ),
        ],
    );
    let bytes = ffx(
        &[(&["ADBE Effect Parade", LEVELS], "Invert Alpha")],
        &[effect],
    );
    let slider = || ParamKind::Slider {
        valid_min: 0.0,
        valid_max: 1.0,
        slider_min: 0.0,
        slider_max: 1.0,
        precision: 0,
        integer: false,
        display: "none".into(),
    };
    let channel = ParamKind::Popup {
        options: ["RGB", "Red", "Green", "Blue", "Alpha"]
            .map(Into::into)
            .into(),
    };
    let mut kinds = vec![channel, ParamKind::ArbitraryData];
    kinds.extend(std::iter::repeat_with(slider).take(5));
    let params = kinds.into_iter().zip(1..).map(|(kind, id)| EffectParamDef {
        id,
        name: format!("Setting {id}"),
        match_name: None,
        kind,
        default: None,
        flags: Default::default(),
    });
    let levels = Arc::new(EffectDef {
        match_name: LEVELS.into(),
        name: "Levels".into(),
        category: String::new(),
        plugin: None,
        params: params.collect(),
        thread_safe: true,
        gpu: false,
    });
    let preset = read_preset(&bytes, &|_| Some(levels.clone())).unwrap();
    let values = &preset.effects[0].values;
    let want = settings.iter().flatten().map(|v| f64::from(*v)).collect();
    assert_eq!(values["param:0002"], Value::FloatList(want));
    // The controls show the channel selected.
    assert_eq!(values["param:0006"], Value::Float(1.0));
    assert_eq!(values["param:0007"], Value::Float(0.0));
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
    let [style, pattern] = preset.styles.as_slice() else {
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
    // At its defaults.
    assert_eq!(pattern.style, "patternFill");
    assert!(pattern.values.is_empty() && preset.skipped.is_empty());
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
                    cstr(b"tdmn", "ADBE Text Character Offset"),
                    tdbs(10.0),
                    // Not added to the animator (hidden): AE drops it.
                    cstr(b"tdmn", "ADBE Text Blur"),
                    tdbs_with(0.0, 3, "effect(\"Gone\")(1)"),
                    // Added at its default value (shown): kept.
                    cstr(b"tdmn", "ADBE Text Fill Hue"),
                    tdbs_flagged(0.0, 1),
                    // No `tdsb`: at the value of one nobody added, left out.
                    cstr(b"tdmn", "ADBE Text Tracking Amount"),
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
                    // Units: Index, ending at the 2nd character.
                    cstr(b"tdmn", "ADBE Text Selector"),
                    list(
                        b"tdgp",
                        &[
                            cstr(b"tdmn", "ADBE Text Percent End"),
                            tdbs(50.0),
                            cstr(b"tdmn", "ADBE Text Index End"),
                            tdbs(2.0),
                            cstr(b"tdmn", "ADBE Text Range Advanced"),
                            list(
                                b"tdgp",
                                &[
                                    cstr(b"tdmn", "ADBE Text Range Units"),
                                    tdbs(2.0),
                                    cstr(b"tdmn", "ADBE Group End"),
                                ],
                            ),
                            cstr(b"tdmn", "ADBE Group End"),
                        ],
                    ),
                    cstr(b"tdmn", "ADBE Text Wiggly Selector"),
                    list(
                        b"tdgp",
                        &[
                            cstr(b"tdmn", "ADBE Text Wiggly Max Amount"),
                            tdbs(80.0),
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
    assert_eq!(
        value(&content.tree, "animator:character_offset"),
        Some(Value::Float(10.0))
    );
    assert!(!content.tree.spec.attrs.contains_key("animator:blur"));
    assert_eq!(
        value(&content.tree, "animator:fill_hue"),
        Some(Value::Float(0.0))
    );
    assert!(!content.tree.spec.attrs.contains_key("animator:tracking"));
    // The selectors are the animator's own children, each of its kind.
    let [range, index, wiggly] = content.tree.children.as_slice() else {
        panic!("{:?}", content.tree)
    };
    assert_eq!(value(range, "end"), Some(Value::Float(50.0)));
    assert_eq!(value(index, "units"), Some(Value::Enum("index".into())));
    assert_eq!(value(index, "end"), Some(Value::Float(2.0)));
    assert_eq!(
        value(wiggly, "selector_type"),
        Some(Value::Enum("wiggly".into()))
    );
    assert_eq!(value(wiggly, "max_amount"), Some(Value::Float(80.0)));
}

/// An effect whose Compositing Options › Effect Opacity has an expression.
fn effect_with_opacity_expression(match_name: &str, expression: &str) -> Vec<u8> {
    let param = format!("{match_name}-0001");
    list(
        b"sspc",
        &[
            utf8_in(b"fnam", "Switch"),
            list(b"parT", &[]),
            list(
                b"tdgp",
                &[
                    cstr(b"tdmn", &param),
                    tdbs(2.0),
                    cstr(b"tdmn", "ADBE Effect Built In Params"),
                    list(
                        b"tdgp",
                        &[
                            cstr(b"tdmn", "ADBE Effect Mask Opacity"),
                            tdbs_with(100.0, 0, expression),
                            cstr(b"tdmn", "ADBE Group End"),
                        ],
                    ),
                    cstr(b"tdmn", "ADBE Group End"),
                ],
            ),
        ],
    )
}

/// A one-dimensional property with keys: (seconds, value).
fn keyed(keys: &[(u32, f64)]) -> Vec<u8> {
    let mut tdb4 = vec![0u8; 124];
    tdb4[2..4].copy_from_slice(&1u16.to_be_bytes());
    let mut header = vec![0u8; 52];
    header[8..12].copy_from_slice(&(keys.len() as u32).to_be_bytes());
    header[16..20].copy_from_slice(&48u32.to_be_bytes());
    let mut data = Vec::new();
    for (time, value) in keys {
        data.extend_from_slice(&time.to_be_bytes());
        data.extend_from_slice(&[1, 1, 0, 0]);
        data.extend_from_slice(&value.to_be_bytes());
        data.extend_from_slice(&[0; 32]);
    }
    let list_ = list(b"list", &[leaf(b"lhd3", &header), leaf(b"ldat", &data)]);
    list(b"tdbs", &[leaf(b"tdb4", &tdb4), list_])
}

/// A preset's first key goes to the playhead, be it a text animator's; the
/// others keep their distance from it (AE 26.2.1).
#[test]
fn ae_presets_start_at_their_first_key_wherever_it_is() {
    let opacity = &[
        "ADBE Text Properties",
        "ADBE Text Animators",
        "ADBE Text Animator",
        "ADBE Text Animator Properties",
        "ADBE Text Opacity",
    ];
    let bytes = ffx(
        &[
            (opacity, "Opacity"),
            (&["ADBE Transform Group", "ADBE Rotate Z"], "Rotation"),
        ],
        &[
            keyed(&[(2, 0.0), (4, 100.0)]),
            keyed(&[(3, 0.0), (5, 90.0)]),
        ],
    );
    let preset = read_preset(&bytes, &|_| None).unwrap();
    let seconds = |times: Vec<bae_model::Time>| -> Vec<f64> {
        times.into_iter().map(bae_model::Time::as_seconds).collect()
    };
    let animator = &preset.contents[0].tree.spec.attrs["animator:opacity"];
    assert_eq!(
        seconds(animator.keyframes.keys().copied().collect()),
        [0.0, 2.0]
    );
    let rotation = preset.properties[0].keys.iter().map(|(t, _)| *t);
    assert_eq!(seconds(rotation.collect()), [1.0, 3.0]);
}

/// An expression on an effect's Effect Opacity (Compositing Options) comes
/// with the preset, as AE 26.2.1 applies it: AE's own Pixelated Dissolve
/// has one on its 12th effect, and BAE read 7 of its 8 expressions.
#[test]
fn ae_presets_keep_expressions_on_effect_opacity() {
    let expression = "effect(\"Reverse Transition\")(1) ? 0 : 100";
    let bytes = ffx(
        &[
            (&["ADBE Effect Parade", "Pseudo/switch"], "Switch"),
            (&["ADBE Effect Parade", "Pseudo/switch"], "Switch 2"),
        ],
        &[
            effect("Pseudo/switch", 1.0),
            effect_with_opacity_expression("Pseudo/switch", expression),
        ],
    );
    let none = |_: &str| -> Option<Arc<EffectDef>> { None };
    let preset = read_preset(&bytes, &none).unwrap();
    let [_, second] = preset.effects.as_slice() else {
        panic!("{preset:?}")
    };
    let opacity = bae_interop_ae::aep::compositing_attr("ADBE Effect Mask Opacity");
    assert_eq!(
        second.expressions.get(&opacity).map(String::as_str),
        Some(expression)
    );
    assert_eq!(second.values.get(&opacity), Some(&Value::Float(100.0)));
    assert_eq!(second.values["param:0001"], Value::Int(2));
}

/// AE keeps the points of a preset's path themselves, not their places in the
/// path's box as a project does. "Boxes - stroked NTSC", its first mask, as
/// AE 26.2.1 ships it.
#[test]
fn ae_preset_paths_are_in_pixels() {
    let floats = |v: &[f32]| v.iter().flat_map(|f| f.to_be_bytes()).collect::<Vec<u8>>();
    let (left, top, right, bottom) = (-130.5, -133.525, -0.9, 119.6);
    let mut head = vec![0xb3, 0xde, 2, 0];
    head.extend(floats(&[left, top, right, bottom]));
    head.extend([1, 0, 0, 0]);
    let corners = [[right, top], [left, top], [left, bottom], [right, bottom]];
    let points: Vec<f32> = (0..4)
        .flat_map(|i| [corners[i], corners[i], corners[(i + 1) % 4]])
        .flatten()
        .collect();
    let mut header = vec![0u8; 52];
    header[8..12].copy_from_slice(&12u32.to_be_bytes());
    header[16..20].copy_from_slice(&8u32.to_be_bytes());
    let points = list(
        b"list",
        &[leaf(b"lhd3", &header), leaf(b"ldat", &floats(&points))],
    );
    let shape = list(b"shap", &[leaf(b"shph", &head), points]);
    let mask = list(
        b"tdgp",
        &[
            cstr(b"tdmn", "ADBE Mask Shape"),
            list(b"om-s", &[tdbs(0.0), list(b"omks", &[shape])]),
            cstr(b"tdmn", "ADBE Group End"),
        ],
    );
    let bytes = ffx(
        &[(&["ADBE Mask Parade", "ADBE Mask Atom"], "Mask 1")],
        &[mask],
    );
    let none = |_: &str| -> Option<Arc<EffectDef>> { None };
    let preset = read_preset(&bytes, &none).unwrap();
    let [content] = preset.contents.as_slice() else {
        panic!("{preset:?}")
    };
    let Some(Value::Bezier(path)) = &content.tree.spec.attrs["path"].value else {
        panic!("{content:?}")
    };
    assert!(path.closed);
    assert_eq!(path.vertices, corners.map(|c| c.map(f64::from)));
    let straight = [&path.in_tangents, &path.out_tangents];
    assert!(straight.iter().all(|t| t.iter().all(|h| *h == [0.0; 2])));
}

/// An effect a preset has switched off comes switched off (Keylight + Key Cleaner +
/// Advanced Spill Suppressor), and one limited to a mask of the preset is limited to
/// that mask (Magnify & Preserve Alpha, whose reference is 0).
#[test]
fn ae_presets_bring_an_effects_switch_and_its_mask() {
    let mut group = list(b"tdbs", &[leaf(b"tdli", &[0; 4])]);
    for mn in [
        "ADBE Effect Path Stream Ref",
        "ADBE Effect Mask",
        "ADBE Effect Mask Parade",
        "ADBE Effect Built In Params",
    ] {
        group = list(b"tdgp", &[cstr(b"tdmn", mn), group]);
    }
    let limited = list(
        b"sspc",
        &[utf8_in(b"fnam", "Magnify"), list(b"parT", &[]), group],
    );
    let off = list(
        b"sspc",
        &[
            utf8_in(b"fnam", "Tint"),
            list(b"parT", &[]),
            list(b"tdgp", &[leaf(b"tdsb", &[0; 4])]),
        ],
    );
    let mut settings = vec![0u8; 48];
    settings[8..12].copy_from_slice(&[0x7f, 0xff, 0xff, 0xff]);
    let bytes = ffx(
        &[
            (&["ADBE Mask Parade", "ADBE Mask Atom"], "Mask 1"),
            (&["ADBE Effect Parade", "ADBE Magnify"], "Magnify"),
            (&["ADBE Effect Parade", "ADBE Tint"], "Tint"),
        ],
        &[leaf(b"mkif", &settings), list(b"tdgp", &[]), limited, off],
    );
    let def = |mn: &str| {
        Some(Arc::new(EffectDef {
            match_name: mn.into(),
            name: mn.into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: true,
            gpu: false,
        }))
    };
    let preset = read_preset(&bytes, &def).unwrap();
    let [magnify, tint] = preset.effects.as_slice() else {
        panic!("{preset:?}")
    };
    assert!(!magnify.disabled && tint.disabled);
    let mask = magnify.values[bae_model::effect::MASK_ATTR].clone();
    let Value::PrimRef(mask) = mask else {
        panic!("{mask:?}")
    };
    assert_eq!(mask.name(), preset.contents[0].tree.name);
}

/// A property a preset only has an expression for keeps the layer's own value,
/// and a point with one is a fraction of the layer it goes on, which `value`
/// reads (AE 26.2.1: Separate XYZ Position, Chip Foil).
#[test]
fn ae_presets_leave_the_value_under_an_expression_to_the_layer() {
    let bytes = ffx_saved_in(
        &[
            (&["ADBE Transform Group", "ADBE Rotate Z"], "Rotation"),
            (&["ADBE Transform Group", "ADBE Opacity"], "Opacity"),
            (&["ADBE Effect Parade", "Pseudo/where"], "Where"),
            (&["ADBE Effect Parade", "Pseudo/where"], "Where 2"),
        ],
        &[
            tdbs_with(15.0, 1, "value + 1"),
            tdbs(0.5),
            point_effect_with("Pseudo/where", [0.5, 0.25], Some("value")),
            point_effect("Pseudo/where", [0.5, 0.25]),
        ],
        [720, 486],
        [0.9, 0.9],
    );
    let preset = read_preset(&bytes, &|_| None).unwrap();
    let [rotation, opacity] = preset.properties.as_slice() else {
        panic!("{preset:?}")
    };
    assert_eq!(rotation.value, None);
    assert_eq!(rotation.expression.as_deref(), Some("value + 1"));
    assert_eq!(opacity.value, Some(Value::Float(50.0)));
    let [with, without] = preset.effects.as_slice() else {
        panic!("{preset:?}")
    };
    assert_eq!(with.values["param:0001"], Value::Vec2([0.5, 0.25]));
    assert_eq!(with.fractions, ["param:0001"]);
    assert_eq!(without.values["param:0001"], Value::Vec2([360.0, 121.5]));
    assert_eq!(without.pixel_aspect, Some(0.9));
    assert!(without.fractions.is_empty());
}
