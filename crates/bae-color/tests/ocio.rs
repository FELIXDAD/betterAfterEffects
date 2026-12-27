//! bae-color's OCIO subset against OpenColorIO 2.6 itself
//! (tools/gen_ocio_vectors.py): the ACES configs shipped with OCIO and a
//! hand-written config that uses every supported transform and LUT format.

#[path = "../tools/ae_ocio.rs"]
mod ae_ocio;

use std::collections::BTreeMap;
use std::path::PathBuf;

use bae_color::ColorError;
use bae_color::ocio::Config;
use serde_json::Value;

fn data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/ocio")
}

fn floats(v: &Value) -> Vec<f64> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect()
}

struct Report {
    compared: usize,
    worst: Vec<(f64, String)>,
    skipped: BTreeMap<String, usize>,
}

fn run(config: &str, tol: f64) -> Report {
    run_at(config, &data_dir().join(config), tol)
}

fn run_at(config: &str, path: &std::path::Path, tol: f64) -> Report {
    let text = std::fs::read_to_string(data_dir().join("vectors.json")).unwrap();
    let data: Value = serde_json::from_str(&text).unwrap();
    let cfg = Config::load(path).unwrap_or_else(|e| panic!("{config}: {e}"));
    let mut report = Report {
        compared: 0,
        worst: Vec::new(),
        skipped: BTreeMap::new(),
    };
    for case in data["configs"][config].as_array().unwrap() {
        let (label, result) = if case["kind"] == "cs" {
            let (s, d) = (case["src"].as_str().unwrap(), case["dst"].as_str().unwrap());
            (format!("{s} -> {d}"), cfg.processor(s, d))
        } else {
            let (s, d, v) = (
                case["src"].as_str().unwrap(),
                case["display"].as_str().unwrap(),
                case["view"].as_str().unwrap(),
            );
            (format!("{s} -> {d} / {v}"), cfg.display_view(s, d, v))
        };
        let t = match result {
            Ok(t) => t,
            Err(ColorError::Unsupported(what)) => {
                *report.skipped.entry(what).or_default() += 1;
                continue;
            }
            Err(ColorError::NotInvertible(what)) => {
                *report.skipped.entry(format!("inverse {what}")).or_default() += 1;
                continue;
            }
            Err(e) => panic!("{config}: {label}: {e}"),
        };
        // Display and log code values only exist in [0, 1] (OCIO bakes some
        // log curves into LUTs that clamp outside it).
        let src_display = cfg
            .space(case["src"].as_str().unwrap())
            .is_ok_and(|s| s.encoding.ends_with("-video") || s.encoding == "log");
        let mut worst = 0.0f64;
        for (i, o) in case["in"]
            .as_array()
            .unwrap()
            .iter()
            .zip(case["out"].as_array().unwrap())
        {
            let (i, o) = (floats(i), floats(o));
            if src_display && i.iter().any(|v| *v > 1.0) {
                continue;
            }
            let got = t.apply_f64([i[0], i[1], i[2]]);
            for c in 0..3 {
                let err = (got[c] - o[c]).abs() / o[c].abs().max(1.0);
                assert!(
                    err <= tol,
                    "{config}: {label}: in {i:?} got {got:?} expected {o:?} (err {err:e})"
                );
                worst = worst.max(err);
            }
        }
        report.compared += 1;
        report.worst.push((worst, label));
    }
    report.worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    eprintln!("{config}: {} conversions compared, worst:", report.compared);
    for (e, l) in report.worst.iter().take(5) {
        eprintln!("  {e:.2e}  {l}");
    }
    for (what, n) in &report.skipped {
        eprintln!("  skipped {n}× unsupported: {what}");
    }
    report
}

#[test]
fn handmade_config_matches_ocio() {
    let r = run("handmade.ocio", 1e-4);
    // Inverse 3D LUTs are the only gap (OCIO inverts them iteratively).
    assert!(
        r.skipped.keys().all(|k| k == "inverse 3D LUT"),
        "{:?}",
        r.skipped
    );
    assert!(r.compared >= 45, "{}", r.compared);
}

#[test]
fn aces_studio_config_matches_ocio() {
    let r = run("studio-config-v5.0.0_aces-v2.1_ocio-v2.6.ocio", 1e-4);
    assert!(r.compared >= 120, "{}", r.compared);
    // Only the documented gaps may be skipped.
    for what in r.skipped.keys() {
        assert!(
            what.contains("ACES-OUTPUT")
                || what.contains("CLOG2")
                || what.contains("APPLE_LOG")
                || what.contains("ACES-LMT")
                || what.contains("NamedTransform"),
            "unexpected unsupported item: {what}"
        );
    }
}

#[test]
fn aces_cg_config_v13_matches_ocio() {
    let r = run("cg-config-v2.2.0_aces-v1.3_ocio-v2.4.ocio", 1e-4);
    assert!(r.compared >= 40, "{}", r.compared);
}

/// The configs After Effects 2026 ships (its OCIO engine uses exactly these),
/// read in place from the AE installation; skipped when AE is not installed.
fn ae_config(key: &str) -> Option<Report> {
    let text = std::fs::read_to_string(data_dir().join("vectors.json")).unwrap();
    let data: Value = serde_json::from_str(&text).unwrap();
    let rel = data["ae_configs"][key].as_str().expect("AE config path");
    let path = ae_ocio::directory().join(rel);
    if !path.try_exists().unwrap() {
        eprintln!("skipping {key}: missing {}", path.display());
        return None;
    }
    assert!(
        !data["configs"][key].is_null(),
        "no reference vectors for {key}"
    );
    Some(run_at(key, &path, 1e-4))
}

#[test]
fn after_effects_aces13_configs_match_ocio() {
    for key in ["ae:ACES 1.3 CG v1.0", "ae:ACES 1.3 Studio v1.0"] {
        if let Some(r) = ae_config(key) {
            assert!(r.compared >= 10, "{key}: {}", r.compared);
        }
    }
}

#[test]
fn after_effects_aces12_config_matches_ocio() {
    if let Some(r) = ae_config("ae:ACES 1.2") {
        assert!(r.compared >= 100, "{}", r.compared);
    }
}

/// What BAE computes for the tables of ACES 1.2, which it does not have, against After Effects'
/// own: how far apart they are, table by table. Skipped when After Effects is not installed.
#[test]
fn the_tables_of_aces12_are_computed() {
    let folder = ae_ocio::directory().join("ACES 1.2");
    if !folder.try_exists().unwrap() {
        return;
    }
    let own = Config::load(&folder.join("config.ocio")).unwrap();
    let computed = bae_color::ocio::config("ACES 1.2").unwrap();
    let levels = [0.002, 0.03, 0.18, 0.5, 1.0, 4.0];
    let mut missing = 0;
    let mut worst: Vec<(f64, String)> = Vec::new();
    // (Each is there again under a short name.)
    for space in own.colorspaces.iter().filter(|s| s.name.contains(" - ")) {
        for to in [true, false] {
            let pair = |config: &Config| match to {
                true => config.processor(&space.name, "ACES - ACES2065-1"),
                false => config.processor("ACES - ACES2065-1", &space.name),
            };
            let Ok(want) = pair(&own) else { continue };
            let Ok(got) = pair(&computed) else {
                missing += 1;
                if to {
                    eprintln!("  not computed: {}", space.name);
                }
                continue;
            };
            let mut most = 0.0f64;
            for r in levels {
                for g in levels {
                    for b in levels {
                        // (Numbers of pictures end at 1.)
                        let scale = if to { 0.25 } else { 1.0 };
                        let rgb = [r * scale, g * scale, b * scale];
                        let (w, g) = (want.apply_f64(rgb), got.apply_f64(rgb));
                        for c in 0..3 {
                            most = most.max((w[c] - g[c]).abs() / w[c].abs().max(1.0));
                        }
                    }
                }
            }
            let way = if to { "to" } else { "from" };
            worst.push((most, format!("{way} {}", space.name)));
        }
    }
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    eprintln!("{} compared, {missing} not computed", worst.len());
    for (most, name) in worst.iter().take(12) {
        eprintln!("  {most:.5}  {name}");
    }
    assert!(worst[0].0 < 0.0015, "{:?}", worst[0]);
}

/// Colours of files as After Effects 26.2.1 has them in the working space, measured once with
/// each of its three configurations
/// (`sampleImage` at 32 bits per channel): configuration, working space, the file's space (empty:
/// the one AE gives it), the file, eight colours.
#[test]
fn files_reach_the_working_space_as_in_after_effects() {
    use bae_color::interpret::Samples;
    use bae_color::{Interpretation, LinearLight, SourceTags, WorkingSpace};
    const WHOLE: [[f64; 3]; 8] = [
        [0.18, 0.18, 0.18],
        [1.0, 1.0, 1.0],
        [0.9, 0.2, 0.05],
        [0.05, 0.5, 0.8],
        [0.35, 0.6, 0.25],
        [0.0, 0.0, 0.0],
        [0.5, 0.5, 0.5],
        [1.0, 0.0, 0.0],
    ];
    const FLOAT: [[f64; 3]; 8] = [
        [0.18, 0.18, 0.18],
        [1.0, 1.0, 1.0],
        [4.0, 0.5, 0.1],
        [0.02, 0.3, 2.5],
        [0.35, 0.6, 0.25],
        [0.0, 0.0, 0.0],
        [-0.1, 0.5, 0.2],
        [16.0, 16.0, 16.0],
    ];
    let measured = std::fs::read_to_string(data_dir().join("ae.txt")).unwrap();
    let mut worst = (0.0, String::new());
    let mut not_drawn = Vec::new();
    for line in measured.lines() {
        let fields: Vec<&str> = line.split('|').collect();
        let [config, working, space, file, colours] = fields[..] else {
            panic!("{line}");
        };
        let working = WorkingSpace::of_ocio(config, working);
        let id = match working.is_managed() {
            true => bae_color::ocio::config(config)
                .unwrap()
                .id_of_file(space, file),
            false => String::new(),
        };
        let how = Interpretation::from_footage_attr(&id).with_linear_light(LinearLight::Off);
        let whole = matches!(file, "a.png" | "a.tif");
        let (inputs, samples) = match whole {
            true => (WHOLE, Samples::Whole),
            false => (FLOAT, Samples::Linear),
        };
        let resolve = bae_color::ae_working_space;
        let to = bae_color::interpret::input_transform(
            &SourceTags::srgb(),
            &how,
            &working,
            samples,
            resolve,
        );
        let Ok(to) = to else {
            not_drawn.push(space.to_owned());
            continue;
        };
        for (input, ae) in inputs.iter().zip(colours.split(';')) {
            let input = input.map(|v| match whole {
                true => (v * 255.0).round() / 255.0,
                false => v,
            });
            let got = to.apply_f64(input);
            for (got, ae) in got.iter().zip(ae.split(' ')) {
                let ae: f64 = ae.parse().unwrap();
                let off = (got - ae).abs() / ae.abs().max(1.0);
                if off > worst.0 {
                    worst = (off, format!("{line}: {input:?} is {got}, AE {ae}"));
                }
            }
        }
    }
    eprintln!("most {worst:?}, not drawn {not_drawn:?}");
    // (AE's PNG reader has 16 bits: 0.0005.)
    assert!(worst.0 < 0.0015, "{worst:?}");
    assert!(not_drawn.is_empty(), "{not_drawn:?}");
}

/// 0.18, 0.5, 0.9 in ACEScg through the views BAE can draw, as After Effects 26.2.1 makes it
/// (OCIO Display Transform on a solid, `sampleImage` at 32 bits per channel).
#[test]
fn views_are_after_effects() {
    type View = (&'static str, [f64; 3]);
    // All 26 it has.
    const ACES12: [View; 26] = [
        ("ACES/sRGB", [0.0, 0.665670, 0.803063]),
        ("ACES/DCDM", [0.532494, 0.615037, 0.787152]),
        ("ACES/DCDM P3D60 Limited", [0.538109, 0.617035, 0.787152]),
        ("ACES/DCDM P3D65 Limited", [0.543504, 0.618958, 0.810831]),
        ("ACES/P3-D60", [0.177030, 0.691000, 0.816153]),
        (
            "ACES/P3-D65 ST2084 1000 nits",
            [0.114558, 0.448370, 0.505376],
        ),
        (
            "ACES/P3-D65 ST2084 2000 nits",
            [0.116442, 0.452728, 0.513878],
        ),
        (
            "ACES/P3-D65 ST2084 4000 nits",
            [0.0702077, 0.455764, 0.520393],
        ),
        ("ACES/P3-DCI D60 simulation", [0.183371, 0.668329, 0.821162]),
        ("ACES/P3-DCI D65 simulation", [0.151061, 0.668229, 0.845581]),
        ("ACES/P3D65", [0.147743, 0.690597, 0.815980]),
        ("ACES/P3D65 D60 simulation", [0.177058, 0.680351, 0.780402]),
        ("ACES/P3D65 Rec.709 Limited", [0.360921, 0.692639, 0.816796]),
        ("ACES/P3D65 ST2084 108 nits", [0.113914, 0.376988, 0.418695]),
        ("ACES/Rec.2020", [0.409727, 0.661589, 0.796792]),
        (
            "ACES/Rec.2020 P3D65 Limited",
            [0.419568, 0.661842, 0.796787],
        ),
        (
            "ACES/Rec.2020 Rec.709 Limited",
            [0.463980, 0.664781, 0.797385],
        ),
        (
            "ACES/Rec.2020 HLG 1000 nits",
            [0.273009, 0.512993, 0.650421],
        ),
        (
            "ACES/Rec.2020 ST2084 1000 nits",
            [0.330205, 0.444855, 0.504722],
        ),
        (
            "ACES/Rec.2020 ST2084 2000 nits",
            [0.329748, 0.449176, 0.513178],
        ),
        (
            "ACES/Rec.2020 ST2084 4000 nits",
            [0.329962, 0.452193, 0.519667],
        ),
        ("ACES/Rec.709", [0.0, 0.683100, 0.813331]),
        ("ACES/Rec.709 D60 sim.", [0.0, 0.669446, 0.770827]),
        ("ACES/sRGB D60 sim.", [0.0, 0.651265, 0.758223]),
        ("ACES/Raw", [0.18, 0.5, 0.9]),
        ("ACES/Log", [0.393753, 0.570589, 0.684434]),
    ];
    const SRGB: &str = "sRGB - Display";
    const REC709: &str = "Rec.1886 Rec.709 - Display";
    const REC2020: &str = "Rec.1886 Rec.2020 - Display";
    const P3: &str = "P3-D65 - Display";
    const HLG: &str = "Rec.2100-HLG - Display";
    const PQ: &str = "Rec.2100-PQ - Display";
    const P3PQ: &str = "ST2084-P3-D65 - Display";
    const DCI: &str = "P3-DCI - Display";
    // (All of the smaller configuration are in the larger one.)
    const ACES13: [(&str, &str, [f64; 3]); 30] = [
        (
            SRGB,
            "ACES 1.0 - SDR Video",
            [-0.842772, 0.666248, 0.803191],
        ),
        (
            SRGB,
            "ACES 1.0 - SDR Video (D60 sim on D65)",
            [-0.661306, 0.651832, 0.758346],
        ),
        (SRGB, "Un-tone-mapped", [-1.01990, 0.759512, 0.986189]),
        (SRGB, "Raw", [0.18, 0.5, 0.9]),
        (REC709, "ACES 1.0 - SDR Video", [0.0, 0.683648, 0.813451]),
        (
            REC709,
            "ACES 1.0 - SDR Video (D60 sim on D65)",
            [0.0, 0.669983, 0.770944],
        ),
        (REC709, "Un-tone-mapped", [0.0, 0.772050, 0.986909]),
        (
            REC2020,
            "ACES 1.0 - SDR Video",
            [0.409970, 0.661964, 0.796889],
        ),
        (
            REC2020,
            "ACES 1.1 - SDR Video (P3 lim)",
            [0.409970, 0.661964, 0.796889],
        ),
        (
            REC2020,
            "ACES 1.1 - SDR Video (Rec.709 lim)",
            [0.464256, 0.665297, 0.797501],
        ),
        (REC2020, "Un-tone-mapped", [0.477247, 0.749013, 0.963104]),
        (
            HLG,
            "ACES 1.1 - HDR Video (1000 nits & Rec.2020 lim)",
            [0.274270, 0.513481, 0.650483],
        ),
        (HLG, "Un-tone-mapped", [0.292618, 0.502557, 0.639716]),
        (
            PQ,
            "ACES 1.1 - HDR Video (1000 nits & Rec.2020 lim)",
            [0.332427, 0.445002, 0.504739],
        ),
        (
            PQ,
            "ACES 1.1 - HDR Video (2000 nits & Rec.2020 lim)",
            [0.332036, 0.449200, 0.513186],
        ),
        (
            PQ,
            "ACES 1.1 - HDR Video (4000 nits & Rec.2020 lim)",
            [0.331709, 0.452451, 0.519750],
        ),
        (PQ, "Un-tone-mapped", [0.342822, 0.440239, 0.499051]),
        (
            P3PQ,
            "ACES 1.1 - HDR Video (1000 nits & P3 lim)",
            [-0.129113, 0.448557, 0.505395],
        ),
        (
            P3PQ,
            "ACES 1.1 - HDR Video (2000 nits & P3 lim)",
            [-0.167778, 0.452777, 0.513884],
        ),
        (
            P3PQ,
            "ACES 1.1 - HDR Video (4000 nits & P3 lim)",
            [-0.170191, 0.456041, 0.520480],
        ),
        (
            P3PQ,
            "ACES 1.1 - HDR Cinema (108 nits & P3 lim)",
            [0.117566, 0.377209, 0.418729],
        ),
        (
            "P3-D60 - Display",
            "ACES 1.0 - SDR Cinema",
            [0.121393, 0.691496, 0.816267],
        ),
        (
            "P3-D60 - Display",
            "Un-tone-mapped",
            [0.295868, 0.776460, 0.968557],
        ),
        (P3, "ACES 1.0 - SDR Cinema", [0.0, 0.691095, 0.816094]),
        (
            P3,
            "ACES 1.1 - SDR Cinema (D60 sim on D65)",
            [0.121412, 0.680839, 0.780511],
        ),
        (
            P3,
            "ACES 1.1 - SDR Cinema (Rec.709 lim)",
            [0.361216, 0.693206, 0.816928],
        ),
        (P3, "Un-tone-mapped", [0.261277, 0.775898, 0.968333]),
        (
            DCI,
            "ACES 1.0 - SDR Cinema (D60 sim on DCI)",
            [0.126962, 0.668808, 0.821296],
        ),
        (
            DCI,
            "ACES 1.1 - SDR Cinema (D65 sim on DCI)",
            [0.0, 0.668710, 0.845721],
        ),
        (DCI, "Un-tone-mapped", [0.109287, 0.776328, 0.968702]),
    ];
    let mut worst = (0.0, String::new());
    let mut check = |config: &str, space: &str, view: &str, ae: [f64; 3]| {
        let read = bae_color::ocio::config(config).unwrap();
        let to = read
            .seen(space, view)
            .unwrap_or_else(|| panic!("{config}: {view}"));
        let got = to.apply_f64([0.18, 0.5, 0.9]);
        for (got, ae) in got.iter().zip(ae) {
            let off = (got - ae).abs();
            if off > worst.0 {
                worst = (off, format!("{config}: {view}: {got}, AE {ae}"));
            }
        }
    };
    for (view, ae) in ACES12 {
        check("ACES 1.2", "ACES - ACEScg", view, ae);
    }
    for (display, view, ae) in ACES13 {
        let view = format!("{display}/{view}");
        check("ACES 1.3 Studio v1.0", "ACEScg", &view, ae);
        let smaller = bae_color::ocio::config("ACES 1.3 CG v1.0").unwrap();
        if smaller.view_called(&view).is_some() {
            check("ACES 1.3 CG v1.0", "ACEScg", &view, ae);
        }
    }
    eprintln!("most {worst:?}");
    assert!(worst.0 < 0.0005, "{worst:?}");
}

/// The Reference Gamut Compression of ACES 1.3, a look of the newer configurations: what lies as
/// far out as it reaches comes to the edge of ACEScg, what is well inside stays.
#[test]
fn far_colours_come_into_the_gamut() {
    let config = bae_color::ocio::config("ACES 1.3 CG v1.0").unwrap();
    let look = "ACES 1.3 Reference Gamut Compression";
    let to = config.look_transform("ACEScg", look, "ACEScg").unwrap();
    for (from, wanted) in [
        ([1.0, -0.264, -0.312], [1.0, 0.0, 0.0]),
        ([-0.147, 1.0, 1.0], [0.0, 1.0, 1.0]),
        ([0.18, 0.5, 0.9], [0.18, 0.5, 0.9]),
        ([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
    ] {
        let got = to.apply_f64(from);
        let near = got.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 1e-6);
        assert!(near, "{from:?}: {got:?}");
    }
}
