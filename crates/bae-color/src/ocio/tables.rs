//! What the tables of the ACES 1.2 configuration hold, computed: its `config.ocio` names 91
//! files (430 MB) that were made from published curves and the Academy's transforms.
//! [`super::Config`] goes by these where a file is not there.

use super::builtin::xyz_to;
use crate::aces::{Device, output};
use crate::lut::{Interpolation, Lut1d, Lut3d};
use crate::math::{Affine, diag};
use crate::ops::{LogOp, NegativeStyle, PowerOp};
use crate::primaries::Chromaticities;
use crate::transfer::TransferFunction as T;
use crate::transform::{ColorOp, ColorTransform};
use std::sync::Arc;

/// The table called `file`, forwards.
pub(super) fn stand_in(file: &str, interpolation: Interpolation) -> Option<ColorTransform> {
    let exact = transform(file)?;
    if !file.ends_with(".spi3d") {
        return Some(exact);
    }
    // As coarse as the file: between its points a very saturated colour is up to a tenth off the
    // transform, and AE shows it so.
    let table = Lut3d {
        interpolation,
        ..sampled(65, &exact)
    };
    Some(ColorTransform::from_ops([ColorOp::Lut3d(Arc::new(table))]))
}

/// What the table called `file` was made from.
pub(super) fn transform(file: &str) -> Option<ColorTransform> {
    let ops = match file.strip_suffix(".spi1d") {
        // The ends of the file: beyond them it has nothing, and stays.
        Some(name) => {
            let (min, max) = match name {
                "ACEScc_to_linear" => (-0.3584, 1.468),
                "ACEScct_to_linear" => (-0.249_136_11, 1.468),
                _ => (0.0, 1.0),
            };
            let mut ops = vec![ColorOp::Clamp { min, max }];
            ops.extend(curve(name)?);
            ops
        }
        None => shown(file.strip_suffix(".spi3d")?)?,
    };
    Some(ColorTransform::from_ops(ops))
}

/// A table of `size³` points of `exact`.
fn sampled(size: usize, exact: &ColorTransform) -> Lut3d {
    let mut table = Lut3d::identity(size);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let part = table.data.len().div_ceil(threads);
    std::thread::scope(|s| {
        for part in table.data.chunks_mut(part) {
            s.spawn(|| {
                for point in part {
                    *point = exact.apply_f64(point.map(f64::from)).map(|v| v as f32);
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
        "Log2_48_nits_Shaper_to_linear" => return Some(vec![ColorOp::Log(SHAPER.inverse())]),
        _ => {}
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

/// `Log2_48_nits_Shaper.RRT.<device>`: from those numbers to a device's.
fn shown(name: &str) -> Option<Vec<ColorOp>> {
    use Chromaticities as C;
    let device = name.strip_prefix("Log2_48_nits_Shaper.RRT.")?;
    let light = |dim, limit, own_white| {
        output(Device {
            dim,
            limit,
            own_white,
        })
    };
    let power = |gamma: f64| {
        ColorOp::Power(PowerOp {
            exponent: [1.0 / gamma; 3],
            negative: NegativeStyle::Clamp,
        })
    };
    let srgb = ColorOp::Encode(T::Srgb);
    // The light of the display, the primaries of its numbers and their curve.
    let (shown, primaries, curve) = match device {
        "sRGB" => (light(true, None, None), C::REC709, srgb),
        "Rec.709" => (light(true, None, None), C::REC709, power(2.4)),
        "Rec.2020" => (light(true, None, None), C::REC2020, power(2.4)),
        "Rec.2020__Rec.709_Limited_" => {
            (light(true, Some(C::REC709), None), C::REC2020, power(2.4))
        }
        "Rec.2020__P3D65_Limited_" => (light(true, Some(C::P3_D65), None), C::REC2020, power(2.4)),
        "P3D65" => (light(false, None, None), C::P3_D65, power(2.6)),
        "P3D65__Rec.709_Limited_" => (light(false, Some(C::REC709), None), C::P3_D65, power(2.6)),
        "sRGB__D60_sim._" => (light(true, None, Some(0.955)), C::REC709, srgb),
        "Rec.709__D60_sim._" => (light(true, None, Some(0.955)), C::REC709, power(2.4)),
        "P3D65__D60_simulation_" => (light(false, None, Some(0.964)), C::P3_D65, power(2.6)),
        _ => return None,
    };
    let mut ops = vec![ColorOp::Log(SHAPER.inverse())];
    ops.extend(shown.ops().iter().cloned());
    ops.push(xyz_to(&primaries));
    ops.push(ColorOp::Clamp { min: 0.0, max: 1.0 });
    ops.push(curve);
    Some(ops)
}
