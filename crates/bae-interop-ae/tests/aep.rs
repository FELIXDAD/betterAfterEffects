//! `.aep` files read directly against AE's own export of the same project:
//! projects saved by AE 26.2.1 (`tests/aep/*.aep.gz`, built by the
//! `build_*.jsx` scripts next to them) and the export script's output for
//! them (`*.bae-interchange.json.gz`).

use std::io::Read as _;
use std::path::{Path, PathBuf};

use bae_interop_ae::time::bae_rate;
use bae_interop_ae::{Interchange, aep};
use bae_model::{
    AttrSpec, BaselineOption, Interpolation, LineOrientation, PrimTree, TextDocument, Value,
};
use serde_json::{Value as Json, json};

const TEXT_DOCUMENT: &str = "ae:ADBE_Text_Properties:ADBE_Text_Document";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/aep")
}

fn gunzip(path: &Path) -> Vec<u8> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap())
        .read_to_end(&mut out)
        .unwrap();
    out
}

fn load(name: &str) -> (Interchange, Interchange) {
    let dir = fixtures();
    let aep_bytes = gunzip(&dir.join(format!("{name}.aep.gz")));
    let read = aep::read_aep(&aep_bytes, &format!("{name}.aep")).unwrap();
    let truth = Interchange::from_slice(&gunzip(
        &dir.join(format!("{name}.bae-interchange.json.gz")),
    ))
    .unwrap();
    (read, truth)
}

fn children<'a>(t: &'a PrimTree, container: &str) -> &'a [PrimTree] {
    t.children
        .iter()
        .find(|c| c.name == container)
        .map_or(&[], |c| &c.children)
}

fn root<'a>(doc: &'a Interchange, name: &str) -> &'a [PrimTree] {
    doc.root(name).map_or(&[], |r| &r.children)
}

fn value<'a>(t: &'a PrimTree, attr: &str) -> Option<&'a Value> {
    t.spec.attrs.get(attr).and_then(|a| a.value.as_ref())
}

fn name(t: &PrimTree) -> String {
    value(t, "name")
        .and_then(Value::as_str)
        .unwrap_or(&t.name)
        .to_owned()
}

/// Close enough: numbers to 1e-4 (relative for big ones), times to 1 ms.
fn close(a: &Value, b: &Value) -> bool {
    let num = |x: f64, y: f64| (x - y).abs() <= 1e-4 * x.abs().max(y.abs()).max(1.0);
    match (a, b) {
        (Value::Float(x), Value::Float(y)) => num(*x, *y),
        (Value::Float(x), Value::Int(y)) | (Value::Int(y), Value::Float(x)) => num(*x, *y as f64),
        (Value::Vec3(x), Value::Vec3(y)) => x.iter().zip(y).all(|(p, q)| num(*p, *q)),
        (Value::Color(x), Value::Color(y)) => x.iter().zip(y).all(|(p, q)| (p - q).abs() < 0.003),
        (Value::Time(x), Value::Time(y)) => (x.0 - y.0).abs() <= 705_600,
        // The export writes AE's decimal NTSC rates (2997/100); the importer
        // turns them into 30000/1001, which is what the reader gives.
        (Value::FrameRate(x), Value::FrameRate(y)) => {
            (bae_rate(*x).as_f64() - bae_rate(*y).as_f64()).abs() < 1e-6
        }
        (Value::PrimRef(x), Value::PrimRef(y)) => x.name() == y.name(),
        // Paths: AE keeps the points as 32-bit floats.
        (Value::Bezier(x), Value::Bezier(y)) => {
            let pts = |p: &[[f64; 2]], q: &[[f64; 2]]| {
                p.len() == q.len()
                    && p.iter()
                        .zip(q)
                        .all(|(a, b)| (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3)
            };
            x.closed == y.closed
                && pts(&x.vertices, &y.vertices)
                && pts(&x.in_tangents, &y.in_tangents)
                && pts(&x.out_tangents, &y.out_tangents)
        }
        _ => a == b,
    }
}

fn check(
    errors: &mut Vec<String>,
    place: &str,
    attr: &str,
    ours: Option<&Value>,
    theirs: Option<&Value>,
) {
    match (ours, theirs) {
        (Some(a), Some(b)) if !close(a, b) => {
            errors.push(format!("{place} {attr}: read {a:?}, AE {b:?}"));
        }
        // AE's layer id: not in the scripted export.
        (Some(_), None) if attr == bae_model::AE_ID => {}
        (Some(a), None) => errors.push(format!("{place} {attr}: read {a:?}, AE has none")),
        _ => {}
    }
}

/// One attribute: its value or keyframes (times, values, interpolation,
/// Bezier eases, spatial tangents, roving, labels) and its expression.
fn compare_attr(
    errors: &mut Vec<String>,
    place: &str,
    attr: &str,
    a: &AttrSpec,
    b: Option<&AttrSpec>,
) {
    let Some(b) = b else {
        // AE's scripts do not see what a plug-in keeps besides its parameters.
        if attr != bae_model::effect::STATE_ATTR {
            errors.push(format!("{place} {attr}: AE has none"));
        }
        return;
    };
    let source = |s: &AttrSpec| s.expression.as_ref().map(|e| e.source.clone());
    if source(a) != source(b) {
        errors.push(format!(
            "{place} {attr}: expression {:?} vs {:?}",
            source(a),
            source(b)
        ));
    }
    if a.keyframes.is_empty() && b.keyframes.is_empty() {
        check(errors, place, attr, a.value.as_ref(), b.value.as_ref());
        return;
    }
    if a.keyframes.len() != b.keyframes.len() {
        errors.push(format!(
            "{place} {attr}: {} keys read, AE {}",
            a.keyframes.len(),
            b.keyframes.len()
        ));
        return;
    }
    for ((ta, ka), (tb, kb)) in a.keyframes.iter().zip(&b.keyframes) {
        let at = format!("{place} {attr} @{}", tb.0);
        check(
            errors,
            &at,
            "time",
            Some(&Value::Time(*ta)),
            Some(&Value::Time(*tb)),
        );
        check(errors, &at, "value", Some(&ka.value), Some(&kb.value));
        if (ka.interp_in, ka.interp_out) != (kb.interp_in, kb.interp_out) {
            errors.push(format!(
                "{at} interpolation {:?} vs {:?}",
                (ka.interp_in, ka.interp_out),
                (kb.interp_in, kb.interp_out)
            ));
        }
        if kb.interp_in == Interpolation::Bezier {
            for (x, y) in ka
                .ease_in
                .iter()
                .zip(&kb.ease_in)
                .chain(ka.ease_out.iter().zip(&kb.ease_out))
            {
                if (x.influence - y.influence).abs() > 1e-3 || (x.speed - y.speed).abs() > 1e-3 {
                    errors.push(format!("{at} ease {x:?} vs {y:?}"));
                }
            }
        }
        // Orientation: AE reports tangents it does not use.
        let spatial = !attr.ends_with("ADBE_Orientation");
        let near = |p: Option<[f64; 3]>, q: Option<[f64; 3]>| match (p, q) {
            (Some(p), Some(q)) => p.iter().zip(&q).all(|(x, y)| (x - y).abs() < 1e-6),
            (p, q) => p == q,
        };
        if spatial
            && kb.spatial_in.is_some()
            && (!near(ka.spatial_in, kb.spatial_in) || !near(ka.spatial_out, kb.spatial_out))
        {
            errors.push(format!(
                "{at} tangents {:?}/{:?} vs {:?}/{:?}",
                ka.spatial_in, ka.spatial_out, kb.spatial_in, kb.spatial_out
            ));
        }
        if ka.flags.roving != kb.flags.roving || ka.label != kb.label {
            errors.push(format!(
                "{at} flags {:?} label {} vs {:?} label {}",
                ka.flags, ka.label, kb.flags, kb.label
            ));
        }
    }
}

/// The prims of `list` under `ours` and `theirs`, attribute by attribute
/// (and their selectors).
fn compare_list(
    errors: &mut Vec<String>,
    place: &str,
    list: &str,
    ours: &PrimTree,
    theirs: &PrimTree,
) {
    let (fa, fb) = (children(ours, list), children(theirs, list));
    if fa.len() != fb.len() {
        errors.push(format!(
            "{place}: {} {list} read, AE {}",
            fa.len(),
            fb.len()
        ));
        return;
    }
    for (ea, eb) in fa.iter().zip(fb) {
        let at = format!("{place} ▸ {}", name(ea));
        for (attr, a) in &ea.spec.attrs {
            // Cue point parameters: the export script cannot read them back
            // (markers_keep_their_cue_point_parameters checks them).
            // Gradient colors: AE scripts cannot read them
            // (gradient_colors_are_read checks them).
            // Curve points: likewise (curves_and_levels_are_read).
            // Effect data (Levels' channels, Hue/Saturation's ranges):
            // likewise (levels_keep_every_channel,
            // hue_saturation_shows_the_selected_range).
            // A pseudo effect's definition: likewise (pseudo_effects_* in
            // the reader's unit tests).
            let curve = matches!(a.value, Some(Value::FloatList(_) | Value::Bytes(_)))
                && attr.starts_with("param:");
            if attr.starts_with("ae:param:")
                || attr == "ae:ADBE_Vector_Grad_Colors"
                || attr == "ae:gradientColorStops"
                || attr == "definition"
                || curve
            {
                continue;
            }
            compare_attr(errors, &at, attr, a, eb.spec.attrs.get(attr));
        }
        compare_list(errors, &at, "selectors", ea, eb);
        compare_list(errors, &at, "contents", ea, eb);
    }
}

/// What the reader gives against the export, attribute by attribute (only
/// attributes the reader writes).
fn compare(read: &Interchange, truth: &Interchange) -> Vec<String> {
    let mut errors = Vec::new();
    for (ours, theirs) in [
        (root(read, "comps"), root(truth, "comps")),
        (root(read, "folders"), root(truth, "folders")),
    ] {
        assert_eq!(ours.len(), theirs.len());
    }
    let assets_theirs = root(truth, "assets");
    for a in root(read, "assets") {
        let Some(ta) = assets_theirs.iter().find(|t| name(t) == name(a)) else {
            errors.push(format!("asset {} not in the export", name(a)));
            continue;
        };
        for attr in [
            "kind",
            "width",
            "height",
            "solid_color",
            "duration",
            "frame_rate",
        ] {
            check(&mut errors, &name(a), attr, value(a, attr), value(ta, attr));
        }
    }
    let comps_theirs = root(truth, "comps");
    for c in root(read, "comps") {
        let Some(tc) = comps_theirs.iter().find(|t| name(t) == name(c)) else {
            errors.push(format!("comp {} not in the export", name(c)));
            continue;
        };
        for attr in [
            "width",
            "height",
            "frame_rate",
            "duration",
            "work_area_start",
            "work_area_duration",
            "bg_color",
            "label",
            "motion_blur",
            "pixel_aspect",
            "motion_blur_samples",
            "shutter_angle",
            "shutter_phase",
        ] {
            check(&mut errors, &name(c), attr, value(c, attr), value(tc, attr));
        }
        compare_list(&mut errors, &name(c), "markers", c, tc);
        let (ls, ts) = (children(c, "layers"), children(tc, "layers"));
        if ls.len() != ts.len() {
            errors.push(format!(
                "{}: {} layers read, AE {}",
                name(c),
                ls.len(),
                ts.len()
            ));
            continue;
        }
        for (l, t) in ls.iter().zip(ts) {
            let place = format!("{} ▸ {}", name(c), name(l));
            for (attr, a) in &l.spec.attrs {
                let b = t.spec.attrs.get(attr);
                // Source Text: against the export's own words (text_documents_*).
                if attr == TEXT_DOCUMENT {
                    continue;
                }
                if attr.starts_with("ae:ADBE_Transform_Group")
                    || attr.starts_with("ae:ADBE_Text_Properties")
                {
                    compare_attr(&mut errors, &place, attr, a, b);
                } else if (!attr.starts_with("ae:") || attr == "ae:effectsActive")
                    // Essential Properties: the export script cannot read them
                    // (essential_graphics_are_read checks them).
                    && !attr.starts_with("essential:")
                {
                    check(
                        &mut errors,
                        &place,
                        attr,
                        a.value.as_ref(),
                        b.and_then(|b| b.value.as_ref()),
                    );
                }
            }
            // Masks, effects, text animators and their selectors, in order:
            // every attribute the reader writes.
            for list in ["markers", "masks", "effects", "animators", "contents"] {
                compare_list(&mut errors, &place, list, l, t);
            }
        }
    }
    errors
}

#[test]
fn aep_files_read_like_ae_exports_them() {
    let mut all = Vec::new();
    for name in [
        "t1", "t2", "t3", "t4", "t5", "t6", "t7", "t8", "t9", "t10", "t11",
    ] {
        let (read, truth) = load(name);
        all.extend(
            compare(&read, &truth)
                .into_iter()
                .map(|e| format!("{name}: {e}")),
        );
    }
    assert!(all.is_empty(), "{}", all.join("\n"));
}

#[test]
fn aep_files_keep_footage_and_solids() {
    let (read, _) = load("t1");
    // Everything in T1 is read: nothing is listed as not read.
    assert!(
        read.report.unsupported.is_empty(),
        "{:?}",
        read.report.unsupported
    );
    // Footage keeps its file; solids their color.
    let assets = root(&read, "assets");
    let tile = assets.iter().find(|a| name(a) == "tile.png").unwrap();
    assert!(
        value(tile, "file:original")
            .and_then(Value::as_str)
            .unwrap()
            .ends_with("/tile.png")
    );
    let red = assets.iter().find(|a| name(a) == "Red Solid").unwrap();
    assert_eq!(
        value(red, "solid_color"),
        Some(&Value::Color([1.0, 0.0, 0.0, 1.0]))
    );
}

#[test]
fn effects_are_read_completely() {
    let (read, _) = load("t4");
    // Everything else in T4's effects is read: a parameter the reader skips
    // would show up here.
    let mut not_read: Vec<_> = read
        .report
        .unsupported
        .iter()
        .filter_map(|r| r.match_name.as_deref())
        .collect();
    not_read.sort_unstable();
    assert!(not_read.is_empty(), "{not_read:?}");
}

#[test]
fn masks_are_read_completely() {
    let (read, _) = load("t5");
    assert!(
        read.report.unsupported.is_empty(),
        "{:?}",
        read.report.unsupported
    );
    let layers = children(&root(&read, "comps")[0], "layers");
    let masks: usize = layers.iter().map(|l| children(l, "masks").len()).sum();
    assert_eq!(masks, 14);
}

/// The export's Source Text values per text layer ("comp ▸ layer"), in key
/// order, as the JSON it wrote (with the AE fields BAE's model leaves out).
fn exported_text(name: &str) -> Vec<(String, Vec<Json>)> {
    let raw: Json = serde_json::from_slice(&gunzip(
        &fixtures().join(format!("{name}.bae-interchange.json.gz")),
    ))
    .unwrap();
    let mut out = Vec::new();
    let list = |v: &Json| v.as_array().cloned().unwrap_or_default();
    let named = |v: &Json, n: &str| list(&v["children"]).into_iter().find(|p| p["name"] == n);
    let comps = list(&raw["prims"])
        .into_iter()
        .find(|p| p["name"] == "comps");
    for c in comps.map_or(Vec::new(), |c| list(&c["children"])) {
        for l in named(&c, "layers").map_or(Vec::new(), |l| list(&l["children"])) {
            let attr = &l["attrs"][TEXT_DOCUMENT];
            let docs = if let Some(keys) = attr["keyframes"].as_object() {
                let mut keys: Vec<_> = keys.iter().collect();
                keys.sort_by_key(|(t, _)| t.parse::<i64>().unwrap());
                keys.iter()
                    .map(|(_, k)| k["value"]["value"].clone())
                    .collect()
            } else if attr["value"].is_object() {
                vec![attr["value"]["value"].clone()]
            } else {
                continue;
            };
            let at = format!("{} ▸ {}", c["name"], l["name"]);
            out.push((at, docs));
        }
    }
    out
}

/// A document in the export script's words.
fn in_export_words(d: &TextDocument) -> Json {
    let s = &d.style;
    let p = &d.paragraph;
    let mut v = json!({
        "text": d.text, "font": s.font, "font_size": s.font_size,
        "fill_color": s.fill_color, "stroke_width": s.stroke_width,
        "stroke_over_fill": s.stroke_over_fill, "tracking": s.tracking,
        "baseline_shift": s.baseline_shift, "faux_bold": s.faux_bold,
        // The fixtures' exports (script 0.2.0) have AE's fractions.
        "horizontal_scale": s.horizontal_scale / 100.0, "vertical_scale": s.vertical_scale / 100.0,
        "faux_italic": s.faux_italic, "all_caps": s.all_caps, "small_caps": s.small_caps,
        "apply_stroke": s.stroke_color.is_some(), "auto_leading": s.leading.is_none(),
        "superscript": s.baseline_option == BaselineOption::Superscript,
        "subscript": s.baseline_option == BaselineOption::Subscript,
        "line_orientation": if d.line_orientation == LineOrientation::Vertical { "vertical" } else { "horizontal" },
        "point_text": d.box_size.is_none(), "justification": p.justification,
        "first_line_indent": p.first_line_indent, "left_indent": p.left_indent,
        "right_indent": p.right_indent, "space_before": p.space_before, "space_after": p.space_after,
    });
    if let Some(c) = s.stroke_color {
        v["stroke_color"] = json!(c);
    }
    if let Some(l) = s.leading {
        v["leading"] = json!(l);
    }
    if let (Some(size), Some(pos)) = (d.box_size, d.box_position) {
        v["box_size"] = json!(size);
        v["box_position"] = json!(pos);
    }
    v
}

fn json_close(a: &Json, b: &Json) -> bool {
    match (a, b) {
        (Json::Number(x), Json::Number(y)) => {
            (x.as_f64().unwrap() - y.as_f64().unwrap()).abs() < 0.003
        }
        (Json::Array(x), Json::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| json_close(p, q))
        }
        _ => a == b,
    }
}

#[test]
fn text_documents_read_like_ae_exports_them() {
    let mut errors = Vec::new();
    let mut checked = 0;
    for name in ["t1", "t4", "t6"] {
        let (read, _) = load(name);
        let ours: Vec<(String, Vec<TextDocument>)> = root(&read, "comps")
            .iter()
            .flat_map(|c| {
                children(c, "layers").iter().filter_map(move |l| {
                    let a = l.spec.attrs.get(TEXT_DOCUMENT)?;
                    let doc = |v: &Value| match v {
                        Value::TextDocument(d) => (**d).clone(),
                        other => panic!("{other:?}"),
                    };
                    let docs = match &a.value {
                        Some(v) => vec![doc(v)],
                        None => a.keyframes.values().map(|k| doc(&k.value)).collect(),
                    };
                    Some((format!("\"{}\" ▸ \"{}\"", c.name, l.name), docs))
                })
            })
            .collect();
        let theirs = exported_text(name);
        assert_eq!(ours.len(), theirs.len(), "{name}: text layers");
        for ((at, docs), (_, raw)) in ours.iter().zip(&theirs) {
            assert_eq!(docs.len(), raw.len(), "{name} {at}: keys");
            for (d, r) in docs.iter().zip(raw) {
                checked += 1;
                let ours = in_export_words(d);
                for (k, v) in ours.as_object().unwrap() {
                    // Without fill AE reports white; the file keeps the color.
                    if k == "fill_color" && r["apply_fill"] == false {
                        continue;
                    }
                    // All Small Caps are drawn as All Caps and read as them;
                    // `allCaps` in AE is only for the latter.
                    if k == "all_caps" && at.ends_with("\"allsmallcaps\"") {
                        assert_eq!(v, true, "{at}");
                        continue;
                    }
                    if !json_close(v, &r[k]) {
                        errors.push(format!("{name} {at} {k}: read {v}, AE {}", r[k]));
                    }
                }
            }
        }
    }
    assert!(checked >= 30, "{checked}");
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn text_style_runs_are_read() {
    let (read, _) = load("t6");
    let layers = children(&root(&read, "comps")[0], "layers");
    let runs = layers.iter().find(|l| l.name == "runs").unwrap();
    let Some(Value::TextDocument(d)) = &runs.spec.attrs[TEXT_DOCUMENT].value else {
        panic!()
    };
    // build_t6.jsx: "Red big" red at 60, "Blue small" blue at 20.
    assert_eq!(d.text, "Red big\rBlue small");
    assert_eq!(
        (d.style_at(0).font_size, d.style_at(0).fill_color),
        (60.0, [1.0, 0.0, 0.0, 1.0])
    );
    assert_eq!(
        (d.style_at(8).font_size, d.style_at(8).fill_color),
        (20.0, [0.0, 0.0, 1.0, 1.0])
    );
    assert_eq!(d.runs.len(), 1, "{:?}", d.runs);
    // Everything in T6's text is read.
    assert!(
        read.report.unsupported.is_empty(),
        "{:?}",
        read.report.unsupported
    );
}

#[test]
fn text_animators_are_read() {
    let (read, _) = load("t7");
    assert!(
        read.report.unsupported.is_empty(),
        "{:?}",
        read.report.unsupported
    );
    let layer = &children(&root(&read, "comps")[0], "layers")[0];
    let animators = children(layer, "animators");
    let selectors: Vec<usize> = animators
        .iter()
        .map(|a| children(a, "selectors").len())
        .collect();
    assert_eq!(selectors, [1, 2, 0]);
    // The range selector's keyed offset and the expression selector's
    // expression came over.
    let range = &children(&animators[0], "selectors")[0];
    assert_eq!(
        range.spec.attrs["ae:ADBE_Text_Index_Offset"]
            .keyframes
            .len(),
        2
    );
    let expr = &children(&animators[1], "selectors")[1];
    assert!(
        expr.spec.attrs["ae:ADBE_Text_Expressible_Amount"]
            .expression
            .is_some()
    );
}

#[test]
fn shape_contents_are_read() {
    let (read, _) = load("t8");
    assert!(
        read.report.unsupported.is_empty(),
        "{:?}",
        read.report.unsupported
    );
    let layer = &children(&root(&read, "comps")[0], "layers")[0];
    let groups = children(layer, "contents");
    let names: Vec<_> = groups.iter().map(name).collect();
    assert_eq!(names, ["Box", "Outer", "Group 1"]);
    // Nested contents, a keyed path, operators by their token.
    let inner = &children(&groups[1], "contents")[0];
    assert_eq!(children(inner, "contents").len(), 4);
    let third = children(&groups[2], "contents");
    assert_eq!(
        third[0].spec.attrs["ae:ADBE_Vector_Shape"].keyframes.len(),
        2
    );
    assert_eq!(
        value(&third[2], "operator"),
        Some(&Value::Enum("repeater".into()))
    );
    assert_eq!(value(&groups[2], "enabled"), Some(&Value::Bool(false)));
}

#[test]
fn markers_keep_their_cue_point_parameters() {
    let (read, _) = load("t9");
    assert!(
        read.report.unsupported.is_empty(),
        "{:?}",
        read.report.unsupported
    );
    let comp = root(&read, "comps")
        .iter()
        .find(|c| name(c) == "Main")
        .unwrap();
    assert_eq!(children(comp, "markers").len(), 3);
    let layer = children(comp, "layers")
        .iter()
        .find(|l| l.name == "remapped")
        .unwrap();
    let marker = &children(layer, "markers")[2];
    // build_t9.jsx: setParameters({speed: "fast", n: "2"}).
    assert_eq!(
        value(marker, "ae:param:speed"),
        Some(&Value::String("fast".into()))
    );
    assert_eq!(
        value(marker, "ae:param:n"),
        Some(&Value::String("2".into()))
    );
    assert_eq!(value(layer, "time_remap_enabled"), Some(&Value::Bool(true)));
}

#[test]
fn gradient_colors_are_read() {
    let (read, _) = load("t10");
    assert!(
        read.report.unsupported.is_empty(),
        "{:?}",
        read.report.unsupported
    );
    let layer = &children(&root(&read, "comps")[0], "layers")[0];
    let mut gradients = Vec::new();
    fn walk<'a>(t: &'a PrimTree, out: &mut Vec<&'a PrimTree>) {
        for c in children(t, "contents") {
            if c.spec
                .prim_type
                .as_ref()
                .is_some_and(|p| p.as_str().starts_with("Gradient"))
            {
                out.push(c);
            }
            walk(c, out);
        }
    }
    walk(layer, &mut gradients);
    let colors = |g: &PrimTree| -> Vec<Vec<f64>> {
        let a = &g.spec.attrs["ae:ADBE_Vector_Grad_Colors"];
        let list = |v: &Value| match v {
            Value::FloatList(l) => l.iter().map(|x| (x * 1000.0).round() / 1000.0).collect(),
            other => panic!("{other:?}"),
        };
        match &a.value {
            Some(v) => vec![list(v)],
            None => a.keyframes.values().map(|k| list(&k.value)).collect(),
        }
    };
    // build_t10.jsx: a stroke black to cyan (two keys), a radial fill yellow,
    // orange at 0.3, magenta, a linear fill red, green at 0.4, blue; opaque.
    let stroke = [0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0];
    assert_eq!(colors(gradients[0]), [stroke.to_vec(), stroke.to_vec()]);
    let radial = [
        0.0, 1.0, 1.0, 0.0, 0.3, 1.0, 0.502, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.3, 1.0, 1.0, 1.0,
    ];
    assert_eq!(colors(gradients[1]), [radial.to_vec()]);
    let linear = [
        0.0, 1.0, 0.0, 0.0, 0.4, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.4, 1.0, 1.0, 1.0,
    ];
    assert_eq!(colors(gradients[2]), [linear.to_vec()]);
    let stops: Vec<_> = gradients
        .iter()
        .map(|g| value(g, "ae:gradientColorStops"))
        .collect();
    assert_eq!(
        stops,
        [
            Some(&Value::Int(2)),
            Some(&Value::Int(3)),
            Some(&Value::Int(3))
        ]
    );
}

#[test]
fn curves_and_levels_are_read() {
    let (read, _) = load("t11");
    assert!(
        read.report.unsupported.is_empty(),
        "{:?}",
        read.report.unsupported
    );
    let layers = children(&root(&read, "comps")[0], "layers");
    let effect = |layer: &str, effect: &str| {
        let l = layers.iter().find(|l| l.name == layer).unwrap();
        children(l, "effects")
            .iter()
            .find(|e| e.name == effect)
            .unwrap()
            .clone()
    };
    let points = |e: &PrimTree| match value(e, "param:0001") {
        Some(Value::FloatList(l)) => l.iter().map(|v| (v * 255.0).round()).collect::<Vec<_>>(),
        other => panic!("{other:?}"),
    };
    // AE's presets: RGB curves (channel 0) through these points (0-255).
    let contrast = effect("Contrast_-_luminance", "Curves");
    assert_eq!(
        points(&contrast),
        [
            0.0, 0.0, 0.0, 0.0, 41.0, 30.0, 0.0, 129.0, 149.0, 0.0, 191.0, 211.0, 0.0, 255.0, 255.0
        ]
    );
    let gray = effect("Grayscale_4", "Curves");
    assert_eq!(
        points(&gray),
        [
            0.0, 0.0, 0.0, 0.0, 62.0, 18.0, 0.0, 193.0, 238.0, 0.0, 255.0, 255.0
        ]
    );
}

#[test]
fn text_paths_name_their_mask() {
    let (read, _) = load("t12");
    assert!(
        read.report.unsupported.is_empty(),
        "{:?}",
        read.report.unsupported
    );
    let layers = children(&root(&read, "comps")[0], "layers");
    let path = |layer: &str| {
        let l = layers.iter().find(|l| l.name == layer).unwrap();
        match value(
            l,
            "ae:ADBE_Text_Properties:ADBE_Text_Path_Options:ADBE_Text_Path",
        ) {
            Some(Value::PrimRef(p)) => Some(p.name().to_owned()),
            None => None,
            other => panic!("{other:?}"),
        }
    };
    // build_t12.jsx: the path is a mask's id, which stays when an earlier
    // mask is removed.
    assert_eq!(path("on_arc").as_deref(), Some("Arc"));
    assert_eq!(path("on_line").as_deref(), Some("Mask_1"));
    assert_eq!(path("after_removal").as_deref(), Some("Third"));
    assert_eq!(path("no_path"), None);
}

#[test]
fn essential_graphics_are_read() {
    let (read, _) = load("t13");
    assert!(
        read.report.unsupported.is_empty(),
        "{:?}",
        read.report.unsupported
    );
    let comps = root(&read, "comps");
    let template = comps.iter().find(|c| name(c) == "Template").unwrap();
    assert_eq!(
        value(template, "essential_name"),
        Some(&Value::String("Lower Third".into()))
    );
    // build_t13.jsx: AE lists the last added first.
    let list: Vec<(String, String, String)> = children(template, "essential")
        .iter()
        .map(|e| {
            let target = match value(e, "target") {
                Some(Value::PrimRef(p)) => p.as_str().to_owned(),
                other => panic!("{other:?}"),
            };
            let attr = value(e, "target_attr")
                .and_then(Value::as_str)
                .unwrap()
                .to_owned();
            (name(e), target, attr)
        })
        .collect();
    let layers = "/comps/Template/layers";
    assert_eq!(
        list,
        [
            (
                "title Position".into(),
                format!("{layers}/title"),
                "ae:ADBE_Transform_Group:ADBE_Position".into()
            ),
            (
                "BG Color".into(),
                format!("{layers}/bg/effects/Fill"),
                "param:0002".into()
            ),
            (
                "BG Opacity".into(),
                format!("{layers}/bg"),
                "ae:ADBE_Transform_Group:ADBE_Opacity".into()
            ),
            (
                "Title Text".into(),
                format!("{layers}/title"),
                "ae:ADBE_Text_Properties:ADBE_Text_Document".into()
            ),
        ]
    );
    let main = comps.iter().find(|c| name(c) == "Main").unwrap();
    let layer = |n: &str| {
        children(main, "layers")
            .iter()
            .find(|l| name(l) == n)
            .unwrap()
            .clone()
    };
    let a = layer("instance A");
    let attr = |l: &PrimTree, i: usize| {
        l.spec
            .attrs
            .get(&format!("essential:Property_{i}"))
            .cloned()
    };
    assert_eq!(
        attr(&a, 1).unwrap().value,
        Some(Value::Vec3([100.0, 200.0, 0.0]))
    );
    let color = attr(&a, 2).unwrap();
    let keys: Vec<&Value> = color.keyframes.values().map(|k| &k.value).collect();
    assert_eq!(
        keys,
        [
            &Value::Color([1.0, 0.0, 0.0, 1.0]),
            &Value::Color([0.0, 1.0, 0.0, 1.0])
        ]
    );
    assert!(close(
        attr(&a, 3).unwrap().value.as_ref().unwrap(),
        &Value::Float(40.0)
    ));
    let Some(Value::TextDocument(text)) = attr(&a, 4).unwrap().value else {
        panic!()
    };
    assert_eq!(text.text, "Override A");
    // B: only the opacity, by an expression.
    let b = layer("instance B");
    let names: Vec<&String> = b
        .spec
        .attrs
        .keys()
        .filter(|k| k.starts_with("essential:"))
        .collect();
    assert_eq!(names, ["essential:Property_3"]);
    assert_eq!(
        attr(&b, 3).unwrap().expression.map(|e| e.source),
        Some("50 + 10 * time".into())
    );
}

#[test]
fn comp_renderers_are_read() {
    let bytes = gunzip(&fixtures().join("t14.aep.gz"));
    let read = aep::read_aep(&bytes, "t14.aep").unwrap();
    // build_t14.jsx; Classic 3D (the default) is not in the file.
    let renderers: Vec<(String, Option<&Value>)> = root(&read, "comps")
        .iter()
        .map(|c| (name(c), value(c, "renderer")))
        .collect();
    let advanced = Value::Enum("advanced_3d".into());
    let cinema = Value::Enum("cinema_4d".into());
    for (comp, want) in [
        ("Classic", None),
        ("Advanced", Some(&advanced)),
        ("Cinema", Some(&cinema)),
    ] {
        assert!(
            renderers.contains(&(comp.to_owned(), want)),
            "{comp}: {renderers:?}"
        );
    }
}

/// Footage AE draws as colour bars keeps what BAE needs to draw them the
/// same: a placeholder's name, size, rate and length (kind `placeholder`),
/// and a missing file's size and path.
#[test]
fn placeholders_and_missing_footage_keep_their_settings() {
    let dir = fixtures();
    let read = aep::read_aep(&gunzip(&dir.join("t15.aep.gz")), "t15.aep").unwrap();
    let assets = root(&read, "assets");
    let placeholder = assets
        .iter()
        .find(|a| name(a) == "Placeholder Clip")
        .unwrap();
    assert_eq!(
        value(placeholder, "kind"),
        Some(&Value::Enum("placeholder".into()))
    );
    assert_eq!(value(placeholder, "width"), Some(&Value::Int(640)));
    assert_eq!(value(placeholder, "height"), Some(&Value::Int(360)));
    assert!(matches!(
        value(placeholder, "frame_rate"),
        Some(Value::FrameRate(r)) if (r.as_f64() - 30.0).abs() < 1e-6
    ));
    assert!(matches!(
        value(placeholder, "duration"),
        Some(Value::Time(t)) if (t.as_seconds() - 10.0).abs() < 1e-6
    ));
    let missing = assets.iter().find(|a| name(a) == "src.png").unwrap();
    assert_eq!(value(missing, "kind"), Some(&Value::Enum("footage".into())));
    assert_eq!(value(missing, "width"), Some(&Value::Int(320)));
    assert_eq!(value(missing, "height"), Some(&Value::Int(180)));
    assert!(
        value(missing, "file:original")
            .and_then(Value::as_str)
            .unwrap()
            .ends_with("/src.png")
    );
}

/// T4's Dropdown Menu Control (a pseudo effect AE defines from XML): the
/// project carries its definition, and the reader keeps it on the effect.
#[test]
fn pseudo_effects_keep_the_definition_the_project_carries() {
    fn find<'a>(trees: &'a [PrimTree], name: &str) -> Option<&'a PrimTree> {
        trees.iter().find_map(|t| {
            (t.name == name)
                .then_some(t)
                .or_else(|| find(&t.children, name))
        })
    }
    let (read, _) = load("t4");
    let fx = find(&read.prims, "Dropdown_Menu_Control").expect("dropdown read");
    let mn = value(fx, "match_name").and_then(Value::as_str).unwrap();
    assert!(aep::is_pseudo(mn), "{mn}");
    let def = bae_interop_ae::carried_definition(&fx.spec.attrs).expect("definition kept");
    assert_eq!(def.match_name, mn);
    let [menu] = def.params.as_slice() else {
        panic!("{:?}", def.params)
    };
    // As AE's Effect Controls show a new Dropdown Menu Control.
    assert_eq!((menu.id, menu.name.as_str()), (1, "Menu"));
    assert_eq!(
        menu.kind,
        bae_model::effect::ParamKind::Popup {
            options: vec!["Item 1".into(), "Item 2".into(), "Item 3".into()]
        }
    );
    assert_eq!(menu.default, Some(Value::Int(1)));
}

/// Mesh Warp's Distortion Mesh becomes BAE's displacement grid.
/// `mesh_warp.aep.gz`: AE 26.2 saved a chart layer with the default 7 × 7
/// mesh as .aepx; vertex (row 3, column 3) was moved by (0.06, 0.04) with its
/// handles and one handle pair of vertex (2, 5) bent, AE opened that and saved
/// it as .aep (and renders the distortion).
#[test]
fn mesh_warp_distortion_reads_as_a_displacement_grid() {
    fn find(t: &PrimTree) -> Option<&[u8]> {
        if let Some(Value::Bytes(b)) = value(t, "param:0004") {
            return Some(b);
        }
        t.children.iter().find_map(find)
    }
    let read = aep::read_aep(
        &gunzip(&fixtures().join("mesh_warp.aep.gz")),
        "mesh_warp.aep",
    )
    .unwrap();
    let grid = read.prims.iter().find_map(find).expect("a Distortion Mesh");
    assert_eq!(grid.len(), 2 + 32 * 32 * 8);
    let node = |i: usize, j: usize| -> [f32; 2] {
        let at = 2 + (j * 32 + i) * 8;
        [0, 4].map(|k| f32::from_le_bytes(grid[at + k..at + k + 4].try_into().unwrap()))
    };
    // Node (13, 13) is at uv 13/31 ≈ 0.419, next to the moved vertex (3/7).
    let [x, y] = node(13, 13);
    assert!(
        (x - 0.06).abs() < 0.01 && (y - 0.04).abs() < 0.01,
        "{x} {y}"
    );
    assert_eq!(node(31, 31), [0.0, 0.0]);
}

/// `footage_tracks.aep`: AE 26.2 imported a movie with sound (`av.mp4`), a
/// still, a WAV and a silent movie (`v.mp4`). Each asset says which tracks it
/// has, so the sound plays and drives Audio Spectrum / Waveform.
#[test]
fn footage_says_whether_it_has_sound_and_pictures() {
    let read = aep::read_aep(
        &gunzip(&fixtures().join("footage_tracks.aep.gz")),
        "footage_tracks.aep",
    )
    .unwrap();
    let assets = root(&read, "assets");
    let tracks = |n: &str| {
        let a = assets.iter().find(|a| name(a) == n).unwrap();
        let flag = |attr| value(a, attr).and_then(Value::as_bool);
        (flag("has_video"), flag("has_audio"))
    };
    assert_eq!(tracks("av.mp4"), (Some(true), Some(true)));
    assert_eq!(tracks("chart.png"), (Some(true), Some(false)));
    assert_eq!(tracks("tones.wav"), (Some(false), Some(true)));
    assert_eq!(tracks("v.mp4"), (Some(true), Some(false)));
}

/// `audio_spectrum.aep`: AE 26.2 comps with a WAV and a solid whose Audio
/// Spectrum runs along the solid's mask (Path: Mask 1).
#[test]
fn audio_spectrum_reads_its_audio_layer_and_mask_path() {
    let read = aep::read_aep(
        &gunzip(&fixtures().join("audio_spectrum.aep.gz")),
        "audio_spectrum.aep",
    )
    .unwrap();
    let comp = root(&read, "comps")
        .iter()
        .find(|c| name(c) == "path_open")
        .unwrap();
    let layers = children(comp, "layers");
    let audio = layers.iter().find(|l| name(l) == "mix.wav").unwrap();
    assert_eq!(value(audio, "kind"), Some(&Value::Enum("audio".into())));
    let solid = layers.iter().find(|l| name(l) == "bg").unwrap();
    let mask = &children(solid, "masks")[0];
    let effect = &children(solid, "effects")[0];
    match value(effect, "param:0004") {
        Some(Value::PrimRef(p)) => {
            assert!(
                p.as_str().ends_with(&format!("/masks/{}", mask.name)),
                "{p}"
            )
        }
        other => panic!("{other:?}"),
    }
    assert!(
        !read.report.unsupported.iter().any(|u| u
            .match_name
            .as_deref()
            .is_some_and(|w| w.contains("AudSpect"))),
        "{:?}",
        read.report.unsupported
    );
}

/// `hue_saturation.aep`: AE 26.2 Hue/Saturation instances set by range
/// (comp "multi": Master hue 10, Reds 90, Yellows 30, Master shown;
/// "reds_only": Reds hue 90, Reds shown). AE keeps the values in the Channel
/// Range data; Hue, Saturation and Lightness show the selected range's.
#[test]
fn hue_saturation_shows_the_selected_range() {
    let read = aep::read_aep(
        &gunzip(&fixtures().join("hue_saturation.aep.gz")),
        "hue_saturation.aep",
    )
    .unwrap();
    let effect = |comp: &str| {
        let comp = root(&read, "comps")
            .iter()
            .find(|c| name(c) == comp)
            .unwrap();
        let layer = &children(comp, "layers")[0];
        children(layer, "effects")[0].clone()
    };
    let hue = |t: &PrimTree| value(t, "param:0004").and_then(Value::as_f64);
    assert_eq!(hue(&effect("multi")), Some(10.0));
    let reds = effect("reds_only");
    assert_eq!(
        value(&reds, "param:0002").and_then(Value::as_f64),
        Some(2.0)
    );
    assert_eq!(hue(&reds), Some(90.0));
    // The Channel Range data as the 45 numbers BAE keeps (so it animates):
    // Reds' hue follows Master's three values and Reds' four range points.
    let Some(Value::FloatList(data)) = value(&reds, "param:0003") else {
        panic!("no Channel Range data");
    };
    assert_eq!((data.len(), data[7]), (45, 90.0));
}

/// `levels_channels.aep`: AE 26.2 Levels set per channel (comp "combo":
/// RGB gamma 1.6, then Red input white 0.6). AE keeps every channel's
/// settings in the Histogram data, which BAE's Levels reads; the controls
/// show RGB's (AE keeps no other channel shown).
#[test]
fn levels_keep_every_channel() {
    let read = aep::read_aep(
        &gunzip(&fixtures().join("levels_channels.aep.gz")),
        "levels_channels.aep",
    )
    .unwrap();
    assert!(
        read.report.unsupported.is_empty(),
        "{:?}",
        read.report.unsupported
    );
    let comp = root(&read, "comps")
        .iter()
        .find(|c| name(c) == "combo")
        .unwrap();
    let effect = &children(&children(comp, "layers")[0], "effects")[0];
    let num = |id: &str| value(effect, id).and_then(Value::as_f64);
    assert_eq!(num("param:0005"), Some(f64::from(1.6f32)));
    assert_eq!(num("param:0004"), Some(1.0));
    let Some(Value::FloatList(data)) = value(effect, "param:0002") else {
        panic!("no Histogram data");
    };
    // Red's input white (channel 1, second value) is kept in the data, which
    // BAE keeps as 25 numbers so that it animates.
    assert_eq!((data.len(), data[6]), (25, f64::from(0.6f32)));
}

/// An effect limited to a mask of its layer (Compositing Options > Masks)
/// refers to that mask (t30: a Fill limited to "Limit", sharp and
/// feathered, and a switched-off Exposure limited to it).
#[test]
fn effect_masks_refer_to_the_layer_mask() {
    let read = aep::read_aep(&gunzip(&fixtures().join("t30.aep.gz")), "t30.aep").unwrap();
    let comps = root(&read, "comps");
    for comp in ["Limited", "Feathered", "Disabled"] {
        let c = comps.iter().find(|c| name(c) == comp).expect(comp);
        let layer = &children(c, "layers")[0];
        let masks = children(layer, "masks");
        let names: Vec<String> = masks.iter().map(name).collect();
        assert_eq!(names[0], "Limit", "{comp}: {names:?}");
        let effect = &children(layer, "effects")[0];
        let Some(Value::PrimRef(mask)) = value(effect, bae_model::effect::MASK_ATTR) else {
            panic!("{comp}: {:?}", effect.spec.attrs.keys().collect::<Vec<_>>());
        };
        assert_eq!(mask.name(), masks[0].name, "{comp}");
        assert!(
            mask.as_str()
                .ends_with(&format!("/masks/{}", masks[0].name))
        );
    }
}
