//! What the tables of the ACES 1.2 configuration hold, computed: its `config.ocio` names 91
//! files (430 MB) that were made from published curves and the Academy's transforms.
//! [`super::Config`] goes by these where a file is not there.

use super::builtin::{hlg_1000, xyz_to};
use crate::aces::{Bright, Device, output, undone};
use crate::lut::{Interpolation, Lut1d, Lut3d};
use crate::math::{Affine, diag};
use crate::ops::{LogOp, NegativeStyle, PowerOp};
use crate::primaries::Chromaticities;
use crate::transfer::TransferFunction as T;
use crate::transform::{ColorOp, ColorTransform};
use std::sync::Arc;

/// The table called `file`, forwards.
pub(super) fn stand_in(file: &str, interpolation: Interpolation) -> Option<ColorTransform> {
    let Some(name) = file.strip_suffix(".spi3d") else {
        return Some(ColorTransform::from_ops(ended(file)?));
    };
    // As coarse as the file: between its points a very saturated colour is up to a tenth off the
    // transform, and AE shows it so.
    let table = match shown(name) {
        Some(exact) => {
            let exact = ColorTransform::from_ops(exact);
            sampled(65, |v| exact.apply_f64(v))
        }
        None => {
            let (device, light, shaper) = unshown(name)?;
            sampled(65, |v| {
                let scene = undone(device, light.apply_f64(v));
                shaper.apply_f64(scene).map(|v| v.clamp(0.0, 1.0))
            })
        }
    };
    Some(ColorTransform::from_ops([ColorOp::Lut3d(Arc::new(
        Lut3d {
            interpolation,
            ..table
        },
    ))]))
}

/// Whether [`stand_in`] has `file`, `backwards` (a curve only) or forwards.
pub(super) fn known(file: &str, backwards: bool) -> bool {
    match file.strip_suffix(".spi3d") {
        Some(name) => !backwards && (shown(name).is_some() || unshown(name).is_some()),
        None => ended(file).is_some(),
    }
}

/// The curve in `file`, no further than the file goes: beyond it stays.
fn ended(file: &str) -> Option<Vec<ColorOp>> {
    let name = file.strip_suffix(".spi1d")?;
    let (min, max) = match name {
        "ACEScc_to_linear" => (-0.3584, 1.468),
        "ACEScct_to_linear" => (-0.249_136_11, 1.468),
        "ADX_CID_to_RLE" => (-0.19, 3.0),
        _ => (0.0, 1.0),
    };
    let mut ops = vec![ColorOp::Clamp { min, max }];
    ops.extend(curve(name)?);
    Some(ops)
}

/// A table of `size³` points of `exact`.
fn sampled(size: usize, exact: impl Fn([f64; 3]) -> [f64; 3] + Sync) -> Lut3d {
    let mut table = Lut3d::identity(size);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let part = table.data.len().div_ceil(threads);
    std::thread::scope(|s| {
        for part in table.data.chunks_mut(part) {
            s.spawn(|| {
                for point in part {
                    *point = exact(point.map(f64::from)).map(|v| v as f32);
                }
            });
        }
    });
    table
}

/// Everything times `by`, then `plus`.
fn scaled(by: f64, plus: f64) -> ColorOp {
    ColorOp::Matrix(Affine {
        m: diag([by; 3]),
        offset: [plus; 3],
    })
}

/// Log → light: `slope · base^((v - offset) / log slope) + …`, below `cut` (on the side of the
/// light) a line.
struct Camera {
    base: f64,
    log_slope: f64,
    log_offset: f64,
    lin_slope: f64,
    lin_offset: f64,
    /// Where the line begins and its slope; `None`: there is none.
    line: Option<(f64, f64)>,
}

impl Camera {
    fn light(self) -> ColorOp {
        ColorOp::Log(LogOp {
            base: self.base,
            log_slope: [self.log_slope; 3],
            log_offset: [self.log_offset; 3],
            lin_slope: [self.lin_slope; 3],
            lin_offset: [self.lin_offset; 3],
            lin_break: self.line.map(|(at, _)| [at; 3]),
            linear_slope: self.line.map(|(_, slope)| [slope; 3]),
            inverse: true,
        })
    }
}

fn curve(name: &str) -> Option<Vec<ColorOp>> {
    let decode = |t| Some(vec![ColorOp::Decode(t)]);
    let encode = |t| Some(vec![ColorOp::Encode(t)]);
    match name {
        "ACEScc_to_linear" => return decode(T::AcesCc),
        "ACEScct_to_linear" => return decode(T::AcesCct),
        "S-Log3_to_linear" => return decode(T::SLog3),
        "V-Log_to_linear" => return decode(T::VLog),
        "V3_LogC_800_to_linear" => return decode(T::LogC3),
        "Dolby_PQ_10000_to_linear" => {
            return Some(vec![ColorOp::Decode(T::Pq), scaled(100.0, 0.0)]);
        }
        "linear_to_sRGB" => return encode(T::Srgb),
        "linear_to_rec709" | "linear_to_rec2020" => return encode(T::Rec709),
        "linear_to_rec1886" => return encode(T::Gamma(2.4)),
        "ACESproxy_to_linear" => {
            // 10 bits: 425 is 2^-2.5, a stop 50.
            let op = LogOp {
                log_slope: [50.0 / 1023.0; 3],
                log_offset: [(425.0 + 2.5 * 50.0) / 1023.0; 3],
                ..LogOp::log(2.0)
            };
            return Some(vec![ColorOp::Log(op.inverse())]);
        }
        "LMT_Shaper_to_linear" => return Some(vec![log2_shaper("LMT")?]),
        "ADX_CID_to_RLE" => return Some(vec![film(3.0, 4096)]),
        "Log2_48_nits_Shaper_to_linear" => return Some(vec![ColorOp::Log(SHAPER.inverse())]),
        _ => {}
    }
    let shaper = |kind: &str| {
        name.strip_prefix(kind)?
            .strip_suffix("_nits_Shaper_to_linear")
    };
    if let Some(ops) = shaper("Dolby_PQ_").and_then(pq_shaper) {
        return Some(ops.to_vec());
    }
    if let Some(op) = shaper("Log2_").and_then(log2_shaper) {
        return Some(vec![op]);
    }
    if let Some(index) = name
        .strip_prefix("V3_LogC_")
        .and_then(|n| n.strip_suffix("_to_linear"))
    {
        return Some(log_c3(index.parse().ok()?));
    }
    Some(match name {
        // ((10^((s - 0.616596 - 0.03) / 0.432699) - 0.037584) · 0.9, of numbers from 64 to 940.
        "S-Log1_to_linear" | "S-Log2_to_linear" => {
            let (gain, line) = match name {
                "S-Log1_to_linear" => (1.0, 5.0),
                _ => (219.0 / 155.0, 3.538_812_785_388_13),
            };
            let from_full = scaled(1023.0 / 876.0, -64.0 / 876.0);
            let light = Camera {
                base: 10.0,
                log_slope: 0.432_699,
                log_offset: 0.616_596 + 0.03,
                lin_slope: 1.0 / gain,
                lin_offset: 0.037_584,
                line: Some((0.0, line)),
            };
            vec![from_full, light.light(), scaled(0.9, 0.0)]
        }
        "REDLog3G10_to_linear" => {
            let light = Camera {
                base: 10.0,
                log_slope: 0.224_282,
                log_offset: 0.0,
                lin_slope: 155.975_327,
                lin_offset: 155.975_327 * 0.01 + 1.0,
                line: Some((-0.01, 15.1927)),
            };
            vec![light.light()]
        }
        "CineonLog_to_linear" => {
            let black = 10f64.powf((95.0 - 685.0) / 300.0);
            let light = Camera {
                base: 10.0,
                log_slope: 300.0 / 1023.0,
                log_offset: 685.0 / 1023.0,
                lin_slope: 1.0 - black,
                lin_offset: black,
                line: None,
            };
            vec![light.light()]
        }
        // (Below black as above it: no mirror, unlike Canon's own.)
        "Canon-Log_to_linear" | "Canon-Log2_to_linear" => {
            let (log_slope, log_offset, scale) = match name {
                "Canon-Log_to_linear" => (0.453_101_79, 0.125_122_48, 10.1596),
                _ => (0.241_360_77, 0.092_864_125, 87.099_375),
            };
            let light = Camera {
                base: 10.0,
                log_slope,
                log_offset,
                lin_slope: scale / 0.9,
                lin_offset: 1.0,
                line: None,
            };
            vec![light.light()]
        }
        "Protune_Flat_to_linear" => {
            let light = Camera {
                base: 113.0,
                log_slope: 1.0,
                log_offset: 0.0,
                lin_slope: 112.0,
                lin_offset: 1.0,
                line: None,
            };
            vec![light.light()]
        }
        "Canon-Log3_to_linear" => vec![ColorOp::Decode(T::CanonLog3)],
        _ => return None,
    })
}

/// ARRI's LogC of ALEV-III cameras at an exposure index, as the configuration's makers
/// computed it (light of the scene, 0.18 a grey card). Above 1600 white would be beyond 1: from
/// 0.8 on a cubic takes it there.
fn log_c3(index: f64) -> Vec<ColorOp> {
    const NOMINAL: f64 = 400.0;
    const BLACK: f64 = 0.003_907;
    const GREY: f64 = 0.01;
    const GAIN: f64 = 0.256_598;
    const OFFSET: f64 = 0.391_007;
    let cut = 1.0 / 9.0;
    let slope = 1.0 / (cut * std::f64::consts::LN_10);
    let offset = f64::log10(cut) - slope * cut;
    let grey = GREY / (index / NOMINAL);
    let gain = ((index / NOMINAL).log2() * (0.89 - 1.0) / 3.0 + 1.0) * GAIN;
    let (mut own, mut nz) = (OFFSET, 0.0);
    for _ in 0..3 {
        nz = ((95.0 / 1023.0 - own) / gain - offset) / slope;
        own = OFFSET - (1.0 + nz).log10() * gain;
    }
    let white = ((1.0 - BLACK) / grey + nz).log10() * gain + own;
    let (a, b) = (1.0 / grey, nz - BLACK / grey);
    let line = slope * a * gain;
    let (s, t) = (4.0 / (0.18 * index), BLACK);
    let (b, a) = (b + a * t, a * s);
    let light = Camera {
        base: 10.0,
        log_slope: gain,
        log_offset: own,
        lin_slope: a,
        lin_offset: b,
        line: Some(((cut - b) / a, line * s)),
    }
    .light();
    match white > 1.0 {
        true => vec![shoulder(white), light],
        false => vec![light],
    }
}

/// Numbers from 0.8 to 1 → 0.8 to `white`: a Hermite cubic, straight on at 0.8.
fn shoulder(white: f64) -> ColorOp {
    const FROM: f64 = 0.8;
    let steep = ((white - FROM) / (1.0 - FROM)).powi(2);
    let size = 4096;
    let entries = (0..size).map(|i| {
        let v = i as f64 / (size - 1) as f64;
        let t = (v - FROM) / (1.0 - FROM);
        let u = 1.0 - t;
        let on = (1.0 + 2.0 * t) * u * u * FROM
            + (3.0 - 2.0 * t) * t * t * white
            + (1.0 - FROM) * t * u * u
            - (1.0 - FROM) * t * t * u * steep;
        [if v > FROM { on } else { v } as f32; 3]
    });
    ColorOp::Lut1d(Arc::new(Lut1d {
        entries: entries.collect(),
        ..Lut1d::identity(size)
    }))
}

/// The numbers the tables of the outputs of 48 nits are indexed with: log2 of the light.
const SHAPER: LogOp = {
    // log2(0.0011857370846 / 0.18) and log2(222.86099243 / 0.18).
    const LOW: f64 = -7.246_051_594_3;
    const HIGH: f64 = 10.273_948_405_7;
    LogOp {
        base: 2.0,
        log_slope: [1.0 / (HIGH - LOW); 3],
        log_offset: [-LOW / (HIGH - LOW); 3],
        lin_slope: [1.0 / 0.18; 3],
        lin_offset: [0.0; 3],
        lin_break: None,
        linear_slope: None,
        inverse: false,
    }
};

/// `Dolby_PQ_<nits>_nits_Shaper_to_linear`: the light of numbers of PQ, all of them between
/// two ends around 0.18.
fn pq_shaper(nits: &str) -> Option<[ColorOp; 2]> {
    let (low, high) = match nits {
        "48" => (-6.5, 6.5),
        "108" => (-12.0, 8.0),
        "1000" => (-12.0, 10.0),
        "2000" => (-12.0, 11.0),
        "4000" => (-12.0, 12.0),
        _ => return None,
    };
    let [low, high] = [low, high].map(|stops: f64| 0.18 * stops.exp2());
    Some([ColorOp::Decode(T::Pq), scaled((high - low) / 100.0, low)])
}

/// `Log2_<nits>_nits_Shaper_to_linear`, and that of the looks.
fn log2_shaper(nits: &str) -> Option<ColorOp> {
    let (low, high) = match nits {
        "LMT" => (-10.0, 6.5),
        "108" => (-12.0, 8.0),
        "1000" => (-12.0, 10.0),
        "2000" => (-12.0, 11.0),
        "4000" => (-12.0, 12.0),
        _ => return None,
    };
    let op = LogOp {
        log_slope: [1.0 / (high - low); 3],
        log_offset: [-low / (high - low); 3],
        lin_slope: [1.0 / 0.18; 3],
        ..LogOp::log(2.0)
    };
    Some(ColorOp::Log(op.inverse()))
}

/// The numbers of a film scan (ADX), `density` of them to 1, → ACES2065-1.
pub(super) fn adx(density: f64) -> Vec<ColorOp> {
    let matrix = |m| {
        ColorOp::Matrix(Affine {
            m,
            offset: [0.0; 3],
        })
    };
    vec![
        scaled(density, -0.19),
        matrix([
            [0.75573, 0.22197, 0.0223],
            [0.05901, 0.96928, -0.02829],
            [0.16134, 0.07406, 0.7646],
        ]),
        film(8.2, 65536),
        ColorOp::Log(LogOp::log(10.0).inverse()),
        // (The most a half float holds, as OpenColorIO has it.)
        ColorOp::Clamp {
            min: 0.0,
            max: 65504.0,
        },
        matrix([
            [0.72286, 0.1263, 0.15084],
            [0.11923, 0.76418, 0.11659],
            [0.01427, 0.08213, 0.90359],
        ]),
    ]
}

/// Density of a film scan (ADX), up to `to`, → log10 of exposure, as the Academy's
/// `ADX10_to_ACES` has it: a table of `size`.
fn film(to: f64, size: usize) -> ColorOp {
    const POINTS: [(f64, f64); 11] = [
        (-0.19, -6.0),
        (0.01, -2.721_718_645),
        (0.028, -2.521_718_645),
        (0.054, -2.321_718_645),
        (0.095, -2.121_718_645),
        (0.145, -1.921_718_645),
        (0.22, -1.721_718_645),
        (0.3, -1.521_718_645),
        (0.4, -1.321_718_645),
        (0.5, -1.121_718_645),
        (0.6, -0.926_545_676_714_876),
    ];
    let line = 100.0 / 55.0;
    let reference = (7120.0 - 1520.0) / 8000.0 * line - 0.18f64.log10();
    let from = -0.19;
    let entries = (0..size).map(|i| {
        let x = from + (to - from) * i as f64 / (size - 1) as f64;
        let above = POINTS.iter().position(|(at, _)| *at >= x);
        let y = match above {
            None => line * x - reference,
            Some(0) => POINTS[0].1,
            Some(i) => {
                let ((a, low), (b, high)) = (POINTS[i - 1], POINTS[i]);
                low + (x - a) / (b - a) * (high - low)
            }
        };
        [y as f32; 3]
    });
    ColorOp::Lut1d(Arc::new(Lut1d {
        entries: entries.collect(),
        domain_min: [from as f32; 3],
        domain_max: [to as f32; 3],
    }))
}

/// `<shaper>.RRT.<device>` and `<shaper>.RRTODT.<device>`: from the shaper's numbers to a
/// device's.
fn shown(name: &str) -> Option<Vec<ColorOp>> {
    let (shaper, device) = name.split_once(".RRT")?;
    let device = device
        .strip_prefix("ODT")
        .unwrap_or(device)
        .strip_prefix('.')?;
    let mut ops = curve(&format!("{shaper}_to_linear"))?;
    let (device, numbers) = display(device)?;
    ops.extend(output(device).ops().iter().cloned());
    ops.extend(numbers);
    Some(ops)
}

/// `InvRRT.<device>.<shaper>` and `InvRRTODT.<device>.<shaper>`: the device, what makes its
/// numbers light (CIE XYZ, D65), and what makes light of the scene the shaper's numbers.
fn unshown(name: &str) -> Option<(Device, ColorTransform, ColorTransform)> {
    let name = name.strip_prefix("InvRRT")?;
    let (device, shaper) = name.strip_prefix("ODT").unwrap_or(name).rsplit_once('.')?;
    let (device, numbers) = display(device.strip_prefix('.')?)?;
    let light = ColorTransform::from_ops(numbers).inverse().ok()?;
    let shaper = ColorTransform::from_ops(curve(&format!("{shaper}_to_linear"))?);
    Some((device, light, shaper.inverse().ok()?))
}

/// A device by the name the tables have, and CIE XYZ (D65) → its numbers.
fn display(device: &str) -> Option<(Device, Vec<ColorOp>)> {
    use Bright as B;
    use Chromaticities as C;
    let plain = Device::default();
    let dim = Device { dim: true, ..plain };
    let own = |own_white: f64, device| Device {
        own_white: Some(own_white),
        scene_white: true,
        ..device
    };
    let limited = |to, device| Device {
        limit: Some(to),
        ..device
    };
    let bright = |bright, to| Device {
        bright: Some(bright),
        limit: Some(to),
        ..plain
    };
    let power = |gamma: f64| {
        ColorOp::Power(PowerOp {
            exponent: [1.0 / gamma; 3],
            negative: NegativeStyle::Clamp,
        })
    };
    let p3 = |white| C { white, ..C::P3_D65 };
    let direct = |to: &C| ColorOp::Matrix(Affine::from_mat3(to.xyz_to_rgb()));
    let screen = |to: &C, curve| vec![xyz_to(to), ColorOp::Clamp { min: 0.0, max: 1.0 }, curve];
    let cinema = |to: ColorOp| vec![to, ColorOp::Clamp { min: 0.0, max: 1.0 }, power(2.6)];
    // X, Y and Z themselves, 52.37 nits at the top.
    let xyz = || vec![scaled(48.0 / 52.37, 0.0), power(2.6)];
    let scene = Device {
        scene_white: true,
        ..plain
    };
    let srgb = ColorOp::Encode(T::Srgb);
    // (No less than black, unlike the transforms of the newer configurations.)
    let light = ColorOp::Clamp {
        min: 0.0,
        max: f64::INFINITY,
    };
    let pq = |to: &C| vec![xyz_to(to), light.clone(), ColorOp::Encode(T::Pq)];
    let hlg = || {
        let [to, scale, surround, curve] = hlg_1000();
        vec![to, light.clone(), scale, surround, curve]
    };
    // The light of the display, and its numbers.
    Some(match device {
        "sRGB" => (dim, screen(&C::REC709, srgb)),
        "sRGB__D60_sim._" => (own(0.955, dim), screen(&C::REC709, srgb)),
        "Rec.709" => (dim, screen(&C::REC709, power(2.4))),
        "Rec.709__D60_sim._" => (own(0.955, dim), screen(&C::REC709, power(2.4))),
        "Rec.2020" => (dim, screen(&C::REC2020, power(2.4))),
        "Rec.2020__Rec.709_Limited_" => (limited(C::REC709, dim), screen(&C::REC2020, power(2.4))),
        "Rec.2020__P3D65_Limited_" => (limited(C::P3_D65, dim), screen(&C::REC2020, power(2.4))),
        "P3D65" => (plain, screen(&C::P3_D65, power(2.6))),
        "P3D65__Rec.709_Limited_" => (limited(C::REC709, plain), screen(&C::P3_D65, power(2.6))),
        "P3D65__D60_simulation_" => (own(0.964, plain), screen(&C::P3_D65, power(2.6))),
        "P3-D60" => (scene, cinema(direct(&p3(C::ACES_AP1.white)))),
        "P3-DCI__D60_simulation_" => (Device::DCI_D60, cinema(direct(&C::DCI_P3))),
        "P3-DCI__D65_simulation_" => (Device::DCI_D65, cinema(direct(&C::DCI_P3))),
        "DCDM" => (scene, xyz()),
        "DCDM__P3D60_Limited_" => (limited(p3(C::ACES_AP1.white), scene), xyz()),
        "DCDM__P3D65_Limited_" => (limited(C::P3_D65, plain), xyz()),
        "P3D65_ST2084__108_nits_" => (bright(B::Nits108, C::P3_D65), pq(&C::P3_D65)),
        "P3-D65_ST2084__1000_nits_" => (bright(B::Nits1000, C::P3_D65), pq(&C::P3_D65)),
        "P3-D65_ST2084__2000_nits_" => (bright(B::Nits2000, C::P3_D65), pq(&C::P3_D65)),
        "P3-D65_ST2084__4000_nits_" => (bright(B::Nits4000, C::P3_D65), pq(&C::P3_D65)),
        "Rec.2020_ST2084__1000_nits_" => (bright(B::Nits1000, C::REC2020), pq(&C::REC2020)),
        "Rec.2020_ST2084__2000_nits_" => (bright(B::Nits2000, C::REC2020), pq(&C::REC2020)),
        "Rec.2020_ST2084__4000_nits_" => (bright(B::Nits4000, C::REC2020), pq(&C::REC2020)),
        "Rec.2020_HLG__1000_nits_" => (bright(B::Nits1000, C::REC2020), hlg()),
        _ => return None,
    })
}
