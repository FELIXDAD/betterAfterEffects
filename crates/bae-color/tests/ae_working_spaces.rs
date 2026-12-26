//! Working spaces against After Effects 26.2.1: `data/ae_working_spaces.json` has what it
//! makes of files of every kind in them. (`crates/bae-render/tests/footage_color.rs`
//! compares the rendered pictures, at every depth.)

use bae_color::interpret::{self, Interpretation, Samples, SourceTags};
use bae_color::{Chromaticities, ColorContext, TransferFunction, WorkingSpace, ae_working_space};

type Rgb = [f32; 3];

fn measured() -> serde_json::Value {
    serde_json::from_str(include_str!("data/ae_working_spaces.json")).unwrap()
}

fn colors(value: &serde_json::Value) -> Vec<Rgb> {
    serde_json::from_value(value.clone()).unwrap()
}

fn of(space: &serde_json::Value) -> WorkingSpace {
    let name = space.as_str().unwrap();
    let space = ae_working_space(name).unwrap_or_else(|| panic!("{name}"));
    WorkingSpace::managed(space)
}

fn near(what: &str, ours: Rgb, ae: Rgb, by: f32) {
    let same = ours.iter().zip(ae).all(|(a, b)| (a - b).abs() <= by);
    assert!(same, "{what}: {ours:?}, AE {ae:?}");
}

#[test]
fn files_come_in_as_in_after_effects() {
    for case in measured()["files"].as_array().unwrap() {
        let working = of(&case["space"]);
        let file = case["file"].as_str().unwrap();
        let coded = |primaries, transfer| SourceTags {
            primaries: Some(primaries),
            transfer: Some(transfer),
            coded: true,
        };
        let light = |primaries| SourceTags {
            primaries: Some(primaries),
            ..SourceTags::default()
        };
        use TransferFunction as T;
        let (hd, uhd) = (Chromaticities::REC709, Chromaticities::REC2020);
        let (tags, samples) = match file {
            "image" => (SourceTags::srgb(), Samples::Whole),
            "sRGB" => (coded(hd, T::Srgb), Samples::Whole),
            "BT.709" => (coded(hd, T::Gamma(2.4)), Samples::Whole),
            "PQ" => (coded(uhd, T::Pq), Samples::Whole),
            "HLG" => (coded(uhd, T::Hlg), Samples::Whole),
            "EXR" => (light(hd), Samples::Linear),
            "EXR AP1" => (light(Chromaticities::ACES_AP1), Samples::Linear),
            other => panic!("{other}"),
        };
        let auto = Interpretation::auto();
        let to = interpret::input_transform(&tags, &auto, &working, samples, ae_working_space);
        let to = to.unwrap();
        for (codes, ae) in colors(&case["codes"]).into_iter().zip(colors(&case["ae"])) {
            // A PNG has no code below 0 and none above 1.
            let ours = to.apply(codes).map(|v| v.clamp(0.0, 1.0));
            // Above white AE's curve of sRGB runs a little lower.
            let bright = file == "EXR" && codes.iter().any(|v| *v > 1.0);
            let by = if bright { 0.0025 } else { 0.0012 };
            // Where a channel has no light, AE's matrices of whole numbers leave a trace.
            let curve = working.space.as_ref().and_then(|s| s.transfer()).unwrap();
            let light = |v: f32| curve.decode(f64::from(v));
            let trace = |i: usize| (light(ours[i]) - light(ae[i])).abs() < 1e-5;
            let ae = [0, 1, 2].map(|i| if trace(i) { ours[i] } else { ae[i] });
            near(
                &format!("{file} in {}: {codes:?}", case["space"]),
                ours,
                ae,
                by,
            );
        }
    }
}

/// With "Compensate for Scene-referred Profiles" off, an EXR's light is the scene's.
#[test]
fn light_is_not_compensated_when_that_is_off() {
    let mut working = WorkingSpace::managed(ae_working_space("ACEScct").unwrap());
    let light = |working: &WorkingSpace| {
        let to = interpret::input_transform(
            &SourceTags::default(),
            &Interpretation::auto().with_override("sRGB IEC61966-2.1"),
            working,
            Samples::Linear,
            ae_working_space,
        );
        let code = to.unwrap().apply([0.18; 3])[1] as f64;
        TransferFunction::AcesCct.decode(code)
    };
    assert!((light(&working) - 0.2239).abs() < 0.0005);
    working.uncompensated = true;
    assert!((light(&working) - 0.18).abs() < 0.0005);
}

#[test]
fn a_display_shows_acescct_as_after_effects() {
    let measured = measured();
    let cases = &measured["to_srgb"];
    let shown = ColorContext::new(of(&"ACEScct".into()));
    let shown = shown.display_transform().unwrap();
    for (codes, ae) in colors(&cases["codes"])
        .into_iter()
        .zip(colors(&cases["ae"]))
    {
        let ours = shown.apply(codes).map(|v| v.clamp(0.0, 1.0));
        near(&format!("{codes:?}"), ours, ae, 0.0015);
    }
}

/// An image looks the same on the display in every working space.
#[test]
fn images_come_out_as_they_came_in() {
    let measured = measured();
    for case in measured["blended"].as_array().unwrap() {
        for linearized in [false, true] {
            let working = of(&case["space"]).linearized(linearized);
            let auto = Interpretation::auto();
            let (tags, whole) = (SourceTags::srgb(), Samples::Whole);
            let to = interpret::input_transform(&tags, &auto, &working, whole, ae_working_space);
            let shown = ColorContext::new(working).display_transform().unwrap();
            let there_and_back = to.unwrap().then(&shown);
            for code in colors(&measured["patches"]) {
                near(
                    &format!("{}", case["space"]),
                    there_and_back.apply(code),
                    code,
                    0.001,
                );
            }
        }
    }
}

#[test]
fn colors_blend_with_a_gamma_of_one_as_in_after_effects() {
    let measured = measured();
    for case in measured["blended"].as_array().unwrap() {
        let working = of(&case["space"]).blend_gamma_1(true);
        let gamma = working.blend_gamma().unwrap() as f32;
        // As AE has them alone: PNG with a cICP chunk of sRGB.
        let alone = measured["files"].as_array().unwrap().iter();
        let alone = alone.filter(|f| f["space"] == case["space"] && f["file"] == "sRGB");
        let alone = colors(&alone.last().unwrap()["ae"]);
        for (code, ae) in alone.into_iter().zip(colors(&case["ae"])) {
            let under = [0.2_f32, 0.6, 0.9];
            let light = |i: usize| 0.5 * (code[i].powf(gamma) + under[i].powf(gamma));
            let ours = [0, 1, 2].map(|i| light(i).powf(1.0 / gamma));
            near(
                &format!("{} over {}", code[0], case["space"]),
                ours,
                ae,
                0.0005,
            );
        }
    }
}
