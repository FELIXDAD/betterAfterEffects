//! The colour profiles of Color Profile Converter, from the numbers their standards and
//! makers publish: primaries, white point, curve. None is read from a profile file.

use std::borrow::Cow;

use bae_color::{
    Affine, Chromaticities, ColorOp, ColorSpace, ColorSpaceKind, ColorTransform, Encoding, LogOp,
    TransferFunction as T, builtin as b, primaries::white,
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

/// Canon Log 2 (2020): code to reflection, whose 18 % grey is 39.8 %.
const CLOG2_SCALE: f64 = 87.099375;
const CLOG2_SLOPE: f64 = 0.24136077;
const CLOG2_OFFSET: f64 = 0.092864125;
/// Canon's reflections are 0.9 of its linear values.
const CANON_REFLECTION: f64 = 0.9;

fn scale(by: f64) -> ColorOp {
    ColorOp::Matrix(Affine::scale([by; 3]))
}

/// Codes from `black` to `white` (of 1) as 0 to 1.
fn range(black: f64, white: f64) -> ColorOp {
    let mut out = Affine::scale([1.0 / (white - black); 3]);
    out.offset = [-black / (white - black); 3];
    ColorOp::Matrix(out)
}

/// A log curve with a linear toe up to `cut`, from code to linear.
fn log(slope: f64, offset: f64, lin: [f64; 2], toe: Option<[f64; 2]>) -> ColorOp {
    ColorOp::Log(LogOp {
        base: 10.0,
        log_slope: [slope; 3],
        log_offset: [offset; 3],
        lin_slope: [lin[0]; 3],
        lin_offset: [lin[1]; 3],
        lin_break: toe.map(|t| [t[0]; 3]),
        linear_slope: toe.map(|t| [t[1]; 3]),
        inverse: true,
    })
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
        let curve = log(c, d, [LOGC3_A, b_], Some([cut, e]));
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
        // PIMA 7667, 10 bits: 384 is black, 894 white.
        "e-sRGB" => {
            let curve = vec![
                range(384.0 / 1023.0, 894.0 / 1023.0),
                ColorOp::Decode(T::Srgb),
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
        "Canon Cinema CLog2" => {
            let light = b::CLOG3_CINEMA_GAMUT.linearized()?;
            let curve = log(CLOG2_SLOPE, CLOG2_OFFSET, [CLOG2_SCALE, 1.0], None);
            steps(light, Encoding::Log, vec![curve, scale(CANON_REFLECTION)])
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
        assert!((grey[1] - 0.18).abs() < 1e-3, "{grey:?}");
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
}
