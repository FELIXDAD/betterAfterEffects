//! The colour profiles of Color Profile Converter, from the numbers their standards and
//! makers publish: primaries, white point, curve. None is read from a profile file.

use std::borrow::Cow;

use bae_color::{
    Affine, Chromaticities, ColorOp, ColorSpace, ColorSpaceKind, ColorTransform, Encoding, LogOp,
    LuminanceGammaOp, TransferFunction as T, builtin as b, primaries::white,
};

/// Profiles made by measuring film, prints and older cameras, and looks: tables without a
/// public formula. AE has them as files of Adobe's and the makers'.
const MEASURED: &[&str] = &[
    "Fujifilm",
    "Kodak",
    "Universal Camera Film",
    "ARRI WCG Preview LUT",
    "ARRIFLEX D-20",
    "Panavision Genesis",
    "Viper FilmStream",
];

/// Profiles of cameras and scenes, whose light AE takes to that of a display and back.
const SCENE: &[&str] = &[
    "ACES",
    "ARRI LogC3",
    "Canon Cinema",
    "HDTV (Rec. 709) 16-235",
    "Panasonic",
    "SDTV",
    "Sony",
];

/// Whether `label` is one of light of the scene.
pub(super) fn is_scene(label: &str) -> bool {
    let other = label.contains(" HLG Scene ") || label == "Rec.709 V-Log";
    other || SCENE.iter().any(|m| label.starts_with(m))
}

/// "Scene-referred Profile Compensation" from the light of a scene to that of a display, in
/// the display's primaries: a video camera's curve, seen as on an sRGB display. (AE 26.2.1;
/// measured with sRGB on the other side.)
pub(super) fn scene_to_display() -> ColorTransform {
    ColorTransform::from_ops(vec![ColorOp::Encode(T::Rec709), ColorOp::Decode(T::Srgb)])
}

/// Whether `label` is one BAE cannot have.
pub(super) fn is_measured(label: &str) -> bool {
    MEASURED.iter().any(|m| label.starts_with(m))
}

/// `[red, green, blue, white]` as chromaticities.
const fn gamut(red: [f64; 2], green: [f64; 2], blue: [f64; 2], white: [f64; 2]) -> Chromaticities {
    Chromaticities {
        red,
        green,
        blue,
        white,
    }
}

/// Illuminants D55 (CIE 15) and E.
const D55: [f64; 2] = [0.33242, 0.34743];
const E: [f64; 2] = [1.0 / 3.0, 1.0 / 3.0];

/// Trinitron tubes and D65: Apple's displays up to 2009.
const APPLE: Chromaticities = gamut([0.625, 0.340], [0.280, 0.595], [0.155, 0.070], white::D65);
/// Radius' PressView displays (P22 phosphors) and D50.
const COLOR_MATCH: Chromaticities =
    gamut([0.630, 0.340], [0.295, 0.605], [0.150, 0.075], white::D50);
/// ROMM RGB, ISO 22028-2 (Kodak's ProPhoto RGB).
const ROMM: Chromaticities = gamut(
    [0.7347, 0.2653],
    [0.1596, 0.8404],
    [0.0366, 0.0001],
    white::D50,
);
/// Lamps of 700, 525 and 450 nm and D50.
const WIDE: Chromaticities = gamut([0.735, 0.265], [0.115, 0.826], [0.157, 0.018], white::D50);
/// The CIE's of 1931: 700, 546.1 and 435.8 nm, equal energy.
const CIE: Chromaticities = gamut([0.735, 0.265], [0.274, 0.717], [0.167, 0.009], E);
const fn p3(white: [f64; 2]) -> Chromaticities {
    Chromaticities {
        white,
        ..Chromaticities::P3_D65
    }
}

/// ARRI's LogC for ALEXA from SUP 3 on, by exposure index: `cut`, `b`, `c`, `d`, `e` of
/// `t > cut ? c * log10(a * t + b) + d : e * t + f` for relative scene exposure, with one
/// `a` ("ALEXA Log C Curve, Usage in VFX", 2017). `f` follows: the two meet at `cut`.
const LOGC3: &[(&str, [f64; 5])] = &[
    ("160", [0.005561, 0.080216, 0.269036, 0.381991, 5.842037]),
    ("200", [0.006208, 0.076621, 0.266007, 0.382478, 5.776265]),
    ("250", [0.006871, 0.072941, 0.262978, 0.382966, 5.710494]),
    ("320", [0.007622, 0.068768, 0.259627, 0.383508, 5.637732]),
    ("400", [0.008318, 0.064901, 0.256598, 0.383999, 5.571960]),
    ("500", [0.009031, 0.060939, 0.253569, 0.384493, 5.506188]),
    ("640", [0.009840, 0.056443, 0.250219, 0.385040, 5.433426]),
    ("800", [0.010591, 0.052272, 0.247190, 0.385537, 5.367655]),
    ("1000", [0.011361, 0.047996, 0.244161, 0.386036, 5.301883]),
    ("1280", [0.012235, 0.043137, 0.240810, 0.386590, 5.229121]),
    ("1600", [0.013047, 0.038625, 0.237781, 0.387093, 5.163350]),
];
const LOGC3_A: f64 = 5.555556;

fn scale(by: f64) -> ColorOp {
    ColorOp::Matrix(Affine::scale([by; 3]))
}

/// Codes from `black` to `white` (of 1) as 0 to 1.
fn range(black: f64, white: f64) -> ColorOp {
    let mut out = Affine::scale([1.0 / (white - black); 3]);
    out.offset = [-black / (white - black); 3];
    ColorOp::Matrix(out)
}

/// The space `label`, or its linear light (`linear`); `None` for one that is not here.
pub(super) fn space(label: &str, linear: bool) -> Option<ColorSpace> {
    let rgb =
        |gamut, curve| ColorSpace::custom_rgb(format!("profile:{label}"), label, gamut, curve);
    // Codes to linear light in steps, then as `light`, a linear space.
    let steps = |light: ColorSpace, encoding, steps: Vec<ColorOp>| {
        if linear {
            return light;
        }
        let light = light.to_reference();
        ColorSpace {
            id: Cow::Owned(format!("profile:{label}")),
            name: Cow::Owned(label.to_owned()),
            encoding,
            kind: ColorSpaceKind::Transform {
                to_reference: ColorTransform::from_ops(steps).then(&light),
                from_reference: None,
            },
        }
    };
    let plain = |gamut| rgb(gamut, T::Linear);
    let cinema = T::Gamma(2.6);
    let hd = Chromaticities::REC709;
    if let Some(ei) = label.strip_prefix("ARRI LogC3 Wide Color Gamut - EI ") {
        let (_, [cut, b_, c, d, e]) = *LOGC3.iter().find(|(name, _)| *name == ei)?;
        let light = b::LOGC3_AWG3.linearized()?;
        let curve = ColorOp::Log(LogOp {
            base: 10.0,
            log_slope: [c; 3],
            log_offset: [d; 3],
            lin_slope: [LOGC3_A; 3],
            lin_offset: [b_; 3],
            lin_break: Some([cut; 3]),
            linear_slope: Some([e; 3]),
            inverse: true,
        });
        return Some(steps(light, Encoding::Log, vec![curve]));
    }
    // PQ whose 1 is a white of so many cd/m² (the decoded 1 is one of 100).
    if let Some((name, nits)) = label.rsplit_once(" PQ W") {
        let gamut = match name {
            "P3 D65" => Chromaticities::P3_D65,
            "Rec.2100" => Chromaticities::REC2020,
            "Rec.709" => hd,
            _ => return None,
        };
        let white: f64 = nits.parse().ok()?;
        let curve = vec![ColorOp::Decode(T::Pq), scale(100.0 / white)];
        return Some(steps(plain(gamut), Encoding::Hdr, curve));
    }
    // HLG as light of the scene, whose 1 is a signal of about so many per cent: what gives a
    // white of 100, 203, 300 and 1000 cd/m² on a display of 1000.
    if let Some((name, signal)) = label.rsplit_once(" HLG Scene W") {
        let gamut = match name {
            "Rec.2100" => Chromaticities::REC2020,
            "Rec.709" => hd,
            _ => return None,
        };
        let white: f64 = match signal {
            "63" => 0.1,
            "75" => 0.203,
            "81" => 0.3,
            "100" => 1.0,
            _ => return None,
        };
        let white = white.powf(1.0 / 1.2);
        let curve = vec![ColorOp::Decode(T::Hlg), scale(1.0 / white)];
        return Some(steps(plain(gamut), Encoding::Hdr, curve));
    }
    // HLG as light of a display of 1000 cd/m² (BT.2100: a gamma of 1.2 of the luminance),
    // whose 1 is a white of so many cd/m².
    if let Some(nits) = label.strip_prefix("Rec.2100 HLG W") {
        let white: f64 = nits.parse().ok()?;
        let display = ColorOp::LuminanceGamma(LuminanceGammaOp {
            weights: [0.2627, 0.678, 0.0593],
            gamma: 1.2,
            least: 0.0,
        });
        let curve = vec![ColorOp::Decode(T::Hlg), display, scale(1000.0 / white)];
        return Some(steps(plain(Chromaticities::REC2020), Encoding::Hdr, curve));
    }
    let found = match label {
        "Apple RGB" => rgb(APPLE, T::Gamma(1.8)),
        "ColorMatch RGB" => rgb(COLOR_MATCH, T::Gamma(1.8)),
        "ProPhoto RGB" => rgb(ROMM, T::Gamma(1.8)),
        "ROMM-RGB" => rgb(ROMM, T::Romm),
        "Wide Gamut RGB" => rgb(WIDE, T::Gamma(563.0 / 256.0)),
        "CIE RGB" => rgb(CIE, T::Gamma(2.2)),
        "SMPTE-C" => rgb(Chromaticities::BT601_525, T::Gamma(2.2)),
        "PAL/SECAM" => rgb(Chromaticities::BT601_625, T::Gamma(2.2)),
        "Rec.601 NTSC Gamma 2.4" => rgb(Chromaticities::BT601_525, T::Gamma(2.4)),
        "Rec.601 PAL Gamma 2.4" => rgb(Chromaticities::BT601_625, T::Gamma(2.4)),
        "P3 D55 Gamma 2.6" => rgb(p3(D55), cinema),
        "P3 D60 Gamma 2.6" => rgb(p3(white::ACES), cinema),
        "P3 D65 Gamma 2.6" => rgb(Chromaticities::P3_D65, cinema),
        "P3 D65 Gamma 2.4" => rgb(Chromaticities::P3_D65, T::Gamma(2.4)),
        "P3 DCI Gamma 2.6" => rgb(Chromaticities::DCI_P3, cinema),
        "P3 D65 PQ" => rgb(Chromaticities::P3_D65, T::Pq),
        "P3 DCI PQ" => rgb(Chromaticities::DCI_P3, T::Pq),
        "Rec.709 PQ" => rgb(hd, T::Pq),
        "Rec.709 V-Log" => rgb(hd, T::VLog),
        "HDTV (Rec. 709) 16-235" | "SDTV NTSC 16-235" | "SDTV PAL 16-235" => {
            let gamut = match label {
                "SDTV NTSC 16-235" => Chromaticities::BT601_525,
                "SDTV PAL 16-235" => Chromaticities::BT601_625,
                _ => hd,
            };
            let curve = vec![
                range(16.0 / 255.0, 235.0 / 255.0),
                ColorOp::Decode(T::Rec709),
            ];
            steps(plain(gamut), Encoding::Sdr, curve)
        }
        // PIMA 7667, 10 bits: 384 is black, 894 white. Its display's black is 1 cd/m², its
        // white 80.
        "e-sRGB" => {
            let curve = vec![
                range(384.0 / 1023.0, 894.0 / 1023.0),
                ColorOp::Decode(T::Srgb),
                range(-1.0 / 79.0, 1.0),
            ];
            steps(plain(hd), Encoding::Sdr, curve)
        }
        // SMPTE ST 428-1: the codes go to 52.37 cd/m², white is 48.
        "DCDM X'Y'Z' D55 Gamma 2.6"
        | "DCDM X'Y'Z' D60 Gamma 2.6"
        | "DCDM X'Y'Z' D65 Gamma 2.6"
        | "DCDM X'Y'Z' DCI Gamma 2.6" => {
            let white = match &label[12..15] {
                "D55" => D55,
                "D60" => white::ACES,
                "D65" => white::D65,
                _ => white::DCI,
            };
            // The codes are X, Y and Z: as light of any primaries with that white.
            let gamut = Chromaticities { white, ..hd };
            let to_rgb = ColorOp::Matrix(Affine::from_mat3(gamut.xyz_to_rgb()));
            let codes = [ColorOp::Decode(cinema), scale(52.37 / 48.0)];
            let codes = codes.into_iter().filter(|_| !linear);
            let ops = codes.chain([to_rgb]).collect::<Vec<_>>();
            ColorSpace {
                id: Cow::Owned(format!(
                    "profile:{label}{}",
                    if linear { "~linear" } else { "" }
                )),
                name: Cow::Owned(label.to_owned()),
                encoding: Encoding::Sdr,
                kind: ColorSpaceKind::Transform {
                    to_reference: ColorTransform::from_ops(ops).then(&plain(gamut).to_reference()),
                    from_reference: None,
                },
            }
        }
        // (AE's have Canon's linear values, not the reflections, which are 0.9 of them.)
        "Canon Cinema CLog2" | "Canon Cinema CLog3" => {
            let curve = match label {
                "Canon Cinema CLog2" => T::CanonLog2,
                _ => T::CanonLog3,
            };
            let light = b::CLOG3_CINEMA_GAMUT.linearized()?;
            let curve = vec![ColorOp::Decode(curve), scale(1.0 / 0.9)];
            steps(light, Encoding::Log, curve)
        }
        _ => return None,
    };
    match linear && matches!(found.kind, ColorSpaceKind::Rgb { .. }) {
        true => found.linearized(),
        false => Some(found),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(label: &str, codes: [f64; 3]) -> [f64; 3] {
        let space = space(label, false).unwrap_or_else(|| panic!("{label}"));
        let gamut = match label {
            l if l.contains("LogC3") => b::LOGC3_AWG3,
            l if l.contains("Canon") => b::CLOG3_CINEMA_GAMUT,
            l if l.starts_with("P3 D65") => b::P3_D65_LINEAR,
            l if l.starts_with("Rec.2100") => b::REC2020_LINEAR,
            _ => b::SRGB_LINEAR,
        };
        let to = gamut.linearized().unwrap();
        let got = space.transform_to(&to).unwrap();
        got.apply(codes.map(|c| c as f32)).map(f64::from)
    }

    /// Red, green and blue as X, Y and Z: published matrices (Bruce Lindbloom, "RGB/XYZ
    /// Matrices", whose white points have more digits).
    #[test]
    fn primaries_give_the_published_matrices() {
        for (gamut, x) in [
            (APPLE, [0.4497288, 0.3162486, 0.1844926]),
            (COLOR_MATCH, [0.5093439, 0.3209071, 0.1339691]),
            (ROMM, [0.7976749, 0.1351917, 0.0313534]),
            (WIDE, [0.7161046, 0.1009296, 0.1471858]),
            (CIE, [0.4887180, 0.3106803, 0.2006017]),
        ] {
            let got = gamut.rgb_to_xyz()[0];
            let near = got.iter().zip(x).all(|(a, b)| (a - b).abs() < 6e-4);
            assert!(near, "{got:?}, not {x:?}");
        }
    }

    /// 18 % grey is code 400 of 1023 in LogC3 whatever the exposure index, 39.8 % in
    /// Canon Log 2 and 42.3 % in V-Log: as ARRI, Canon and Panasonic say.
    #[test]
    fn mid_grey_is_where_the_makers_put_it() {
        for (ei, [cut, b_, c, d, e]) in LOGC3 {
            let grey = c * (LOGC3_A * 0.18 + b_).log10() + d;
            assert!((grey - 400.0 / 1023.0).abs() < 1e-3, "EI {ei}: {grey}");
            // The toe goes on as steep as the curve ends.
            let slope = c * LOGC3_A / ((LOGC3_A * cut + b_) * std::f64::consts::LN_10);
            assert!((slope / e - 1.0).abs() < 1e-3, "EI {ei}: {slope}, {e}");
            let label = format!("ARRI LogC3 Wide Color Gamut - EI {ei}");
            let got = light(&label, [grey; 3]);
            assert!(got.iter().all(|v| (v - 0.18).abs() < 1e-6), "{got:?}");
        }
        let grey = light("Canon Cinema CLog2", [0.398; 3]);
        // (A reflection is 0.9 of Canon's linear value.)
        assert!((0.9 * grey[1] - 0.18).abs() < 1e-3, "{grey:?}");
        let grey = light("Rec.709 V-Log", [0.423; 3]);
        assert!((grey[1] - 0.18).abs() < 1e-3, "{grey:?}");
    }

    #[test]
    fn white_is_one() {
        for (label, code) in [
            ("Apple RGB", 1.0),
            ("ColorMatch RGB", 1.0),
            ("ProPhoto RGB", 1.0),
            ("ROMM-RGB", 1.0),
            ("Wide Gamut RGB", 1.0),
            ("CIE RGB", 1.0),
            ("P3 DCI Gamma 2.6", 1.0),
            ("P3 D55 Gamma 2.6", 1.0),
            ("HDTV (Rec. 709) 16-235", 235.0 / 255.0),
            ("SDTV PAL 16-235", 235.0 / 255.0),
            ("e-sRGB", 894.0 / 1023.0),
            // 203 cd/m² are 58 % of PQ (BT.2408), 100 are 50.8 %.
            ("Rec.2100 PQ W203", 0.5806888),
            ("P3 D65 PQ W100", 0.5080784),
            // BT.2408: 203 cd/m² are 75 % of HLG.
            ("Rec.2100 HLG W203", 0.75),
            ("Rec.2100 HLG Scene W100", 1.0),
            ("Rec.2100 HLG Scene W75", 0.75),
            ("Rec.709 HLG Scene W63", 0.6296),
        ] {
            let got = light(label, [code; 3]);
            let one = got.iter().all(|v| (v - 1.0).abs() < 2e-3);
            assert!(one, "{label}: {got:?}");
        }
        // The codes of 48 cd/m² of D65: X 0.9505, Y 1, Z 1.0888 (ST 428-1).
        let code = |v: f64| (v * 48.0 / 52.37_f64).powf(1.0 / 2.6);
        let got = light(
            "DCDM X'Y'Z' D65 Gamma 2.6",
            [0.95046, 1.0, 1.08906].map(code),
        );
        assert!(got.iter().all(|v| (v - 1.0).abs() < 1e-3), "{got:?}");
    }

    /// What no curve and no gamut is known for says so, and what the menus call not available
    /// is nothing but that.
    #[test]
    fn a_menu_entry_is_a_profile_or_says_that_it_is_not() {
        let missing: Vec<_> = super::super::aliases::every_profile()
            .filter(|l| !is_measured(l) && !super::super::aliases::is_known(l))
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
    }

    /// What goes into a profile comes out of it.
    #[test]
    fn every_profile_goes_both_ways() {
        for label in super::super::aliases::every_profile() {
            let Some(there) = space(label, false) else {
                continue;
            };
            let to = b::SRGB_LINEAR.transform_to(&there).unwrap();
            let back = there.transform_to(&b::SRGB_LINEAR).unwrap();
            for rgb in [[0.18; 3], [0.9, 0.4, 0.2], [0.02, 0.03, 0.5]] {
                let got = back.apply(to.apply(rgb));
                let same = got.iter().zip(rgb).all(|(a, b)| (a - b).abs() < 1e-4);
                assert!(same, "{label}: {got:?}, not {rgb:?}");
            }
            assert!(space(label, true).unwrap().transform_to(&b::SRGB).is_ok());
        }
    }

    /// What AE 26.2.1 makes of four colours, from a profile to sRGB (`true`) and back.
    #[test]
    fn profiles_as_ae() {
        use super::super::aliases::{places, profile_processor};
        let codes = [
            [51.0, 51.0, 51.0],
            [153.0, 153.0, 153.0],
            [191.0, 64.0, 64.0],
            [224.0, 172.0, 142.0],
        ];
        let srgb = places("sRGB IEC61966-2.1");
        #[rustfmt::skip]
        let from_ae = [
        (true, "Project Working Space", [[39.6, 39.8, 39.8], [147.4, 147.2, 147.2], [187.6, 53.6, 53.3], [222.2, 167.4, 135.7]]),
        (false, "Project Working Space", [[61.7, 61.6, 61.5], [158.4, 158.3, 158.3], [194.2, 74.0, 73.9], [225.7, 176.4, 147.9]]),
        (true, "Embedded", [[47.5, 47.5, 47.7], [154.4, 154.6, 154.3], [220.9, 61.8, 61.8], [241.3, 173.5, 141.9]]),
        (false, "Apple RGB", [[38.5, 38.4, 38.5], [135.1, 135.1, 135.0], [171.5, 42.8, 48.7], [213.3, 154.9, 122.1]]),
        (true, "ProPhoto RGB", [[66.3, 66.4, 66.6], [169.2, 169.2, 169.3], [255.0, 0.0, 79.1], [255.0, 174.1, 153.8]]),
        (false, "Wide Gamut RGB", [[54.2, 54.1, 54.1], [151.5, 151.4, 151.6], [154.0, 87.8, 69.1], [203.4, 174.4, 144.2]]),
        (true, "ACEScg ACES Working Space AMPAS S-2014-004", [[110.7, 110.6, 110.6], [197.4, 197.5, 197.4], [255.0, 106.1, 121.9], [255.0, 205.4, 186.0]]),
        (false, "ACEScg ACES Working Space AMPAS S-2014-004", [[14.2, 14.0, 14.1], [93.4, 93.1, 93.2], [95.6, 28.6, 22.8], [164.0, 121.9, 87.2]]),
        (true, "ARRI LogC3 Wide Color Gamut - EI 320", [[26.0, 26.1, 26.1], [255.0, 255.0, 255.0], [255.0, 0.0, 0.0], [255.0, 255.0, 106.8]]),
        (false, "ARRI LogC3 Wide Color Gamut - EI 1600", [[70.8, 70.7, 70.6], [118.0, 117.8, 117.8], [119.1, 84.1, 81.4], [132.6, 123.0, 116.3]]),
        (false, "Canon Cinema CLog2", [[70.9, 70.6, 70.7], [117.0, 117.0, 117.0], [115.7, 88.5, 83.2], [130.8, 123.1, 116.9]]),
        (true, "Panasonic V-Gamut V-Log", [[15.7, 15.8, 15.8], [255.0, 255.0, 255.0], [255.0, 0.0, 0.0], [255.0, 91.5, 75.3]]),
        (true, "Rec.2100 HLG W203", [[46.3, 46.2, 46.2], [172.9, 172.9, 172.9], [255.0, 0.0, 63.1], [255.0, 192.6, 158.0]]),
        (false, "Rec.2100 HLG W300", [[64.6, 64.9, 64.5], [158.6, 158.5, 158.4], [169.6, 90.5, 76.1], [189.4, 171.4, 149.8]]),
        (true, "Rec.2100 HLG Scene W75", [[47.9, 47.9, 47.8], [176.8, 176.8, 176.8], [255.0, 0.0, 55.2], [255.0, 185.4, 147.4]]),
        (true, "Rec.2100 PQ W203", [[28.4, 28.6, 28.2], [255.0, 255.0, 255.0], [255.0, 0.0, 0.0], [255.0, 227.0, 161.9]]),
        (false, "P3 D65 PQ W100", [[56.0, 56.0, 56.1], [101.5, 101.8, 101.5], [109.1, 68.6, 66.5], [120.0, 108.3, 99.5]]),
        (false, "DCDM X'Y'Z' D65 Gamma 2.6", [[65.0, 66.4, 68.6], [155.9, 158.9, 164.0], [143.0, 119.2, 86.0], [189.5, 185.0, 159.2]]),
        (false, "SDTV NTSC 16-235", [[59.9, 59.9, 59.9], [147.4, 147.4, 147.3], [184.8, 66.9, 71.4], [211.1, 163.1, 138.3]]),
        (true, "e-sRGB", [[0.0, 0.0, 0.0], [118.2, 118.1, 118.4], [192.5, 0.0, 0.0], [255.0, 155.2, 97.5]]),
        ];
        for (input, label, ae) in from_ae {
            let (i, o) = places(label);
            let s = if input { (i, srgb.1) } else { (srgb.0, o) };
            let s = [s.0.unwrap(), 0, s.1.unwrap(), 0, 3, 1, 1, 0, 0];
            let t = profile_processor(s).unwrap();
            for (code, ae) in codes.into_iter().zip(ae) {
                // (Beyond white AE's profiles run out of numbers, a few levels off.)
                if ae.iter().any(|v| *v > 254.0) {
                    continue;
                }
                let got = t.apply_f64(code.map(|c: f64| c / 255.0));
                let got = got.map(|v| v.clamp(0.0, 1.0) * 255.0);
                let near = got
                    .iter()
                    .zip(ae)
                    .all(|(g, a): (_, f64)| (g - a).abs() < 0.6);
                assert!(
                    near,
                    "{label}, input {input}: {code:?} is {got:?}, not {ae:?}"
                );
            }
        }
    }
}
