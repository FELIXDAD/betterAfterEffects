//! `.aep` files read directly against AE's own export of the same project:
//! projects saved by AE 26.2.1 (`tests/aep/*.aep.gz`, built by the
//! `build_*.jsx` scripts next to them) and the export script's output for
//! them (`*.bae-interchange.json.gz`).

use std::io::Read as _;
use std::path::{Path, PathBuf};

use bae_interop_ae::time::bae_rate;
use bae_interop_ae::{Interchange, aep};
use bae_model::{AttrSpec, Interpolation, PrimTree, Value};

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
        errors.push(format!("{place} {attr}: AE has none"));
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
        ] {
            check(&mut errors, &name(c), attr, value(c, attr), value(tc, attr));
        }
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
                if attr.starts_with("ae:ADBE_Transform_Group") {
                    compare_attr(&mut errors, &place, attr, a, b);
                } else if !attr.starts_with("ae:") || attr == "ae:effectsActive" {
                    check(
                        &mut errors,
                        &place,
                        attr,
                        a.value.as_ref(),
                        b.and_then(|b| b.value.as_ref()),
                    );
                }
            }
            // Masks and effects, in order: every attribute the reader writes.
            for list in ["masks", "effects"] {
                let (fa, fb) = (children(l, list), children(t, list));
                if fa.len() != fb.len() {
                    errors.push(format!(
                        "{place}: {} {list} read, AE {}",
                        fa.len(),
                        fb.len()
                    ));
                    continue;
                }
                for (ea, eb) in fa.iter().zip(fb) {
                    let at = format!("{place} ▸ {}", name(ea));
                    for (attr, a) in &ea.spec.attrs {
                        compare_attr(&mut errors, &at, attr, a, eb.spec.attrs.get(attr));
                    }
                }
            }
        }
    }
    errors
}

#[test]
fn aep_files_read_like_ae_exports_them() {
    let mut all = Vec::new();
    for name in ["t1", "t2", "t3", "t4", "t5"] {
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
fn aep_files_import_and_report_what_is_not_read() {
    let (read, _) = load("t1");
    // Text and shapes are in the project: listed, not guessed.
    let not_read: Vec<_> = read
        .report
        .unsupported
        .iter()
        .filter_map(|r| r.match_name.as_deref())
        .collect();
    assert!(not_read.contains(&"ADBE Text Properties"), "{not_read:?}");
    assert!(
        not_read.contains(&"ADBE Root Vectors Group"),
        "{not_read:?}"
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
fn effects_are_read_and_only_custom_data_is_reported() {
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
    assert_eq!(not_read, ["ADBE CurvesCustom-0001", "ADBE Text Properties"]);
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
