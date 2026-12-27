//! The Academy's output transforms of ACES 1.x: from light of the scene (ACES2065-1) to that of
//! a display, with the tone scale and the colour changes everybody calls "the ACES look". The
//! constants and steps are those of the Academy's reference code (aces-dev 1.2, Reference
//! Rendering Transform and Output Device Transforms), which OpenColorIO's built-in transforms
//! `ACES-OUTPUT - …_1.0` and `_1.1` follow.

use crate::math::{Affine, Mat3, diag};
use crate::ops::LuminanceGammaOp;
use crate::primaries::Chromaticities;
use crate::transform::{ColorOp, ColorTransform};

/// A step of the output transforms that is no matrix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AcesOp {
    /// The Reference Rendering Transform's glow of dark, saturated colours and its darker reds,
    /// in ACES2065-1.
    Look,
    /// Its tone scale and that of the devices of 48 nits (cinemas, and monitors of 100), to
    /// light from 0 to 1, in ACEScg.
    Tone48,
}

const GLOW_GAIN: f64 = 0.05;
const GLOW_MID: f64 = 0.08;
const RED_SCALE: f64 = 0.82;
const RED_PIVOT: f64 = 0.03;
const RED_WIDTH: f64 = 135.0;
const RRT_SATURATION: f64 = 0.96;
/// Of the devices in a dim room.
const DIM_SATURATION: f64 = 0.93;
const DIM_GAMMA: f64 = 0.9811;
/// Red, green and blue of ACEScg in the luminance.
const LUMINANCE: [f64; 3] = [
    0.272_228_716_780_914_5,
    0.674_081_765_811_148_3,
    0.053_689_517_407_937_05,
];
const WHITE: f64 = 48.0;
const BLACK: f64 = WHITE / 2400.0;

/// A tone scale: quadratic B-splines over log10 of what goes in, as many pieces below the middle
/// as above, and a line beyond.
struct Spline {
    /// log10 of the ends and the middle, in and out.
    low: [f64; 2],
    middle: [f64; 2],
    high: [f64; 2],
    slope_high: f64,
    coefs_low: &'static [f64],
    coefs_high: &'static [f64],
}

/// The Reference Rendering Transform's.
const RRT: Spline = Spline {
    // 0.18 × 2^-15 → 0.0001, 0.18 → 4.8, 0.18 × 2^18 → 10000.
    low: [-5.260_177_429_853_1, -4.0],
    middle: [-0.744_727_494_896_694, 0.681_241_237_375_587],
    high: [4.673_812_427_050_971, 4.0],
    slope_high: 0.0,
    coefs_low: &[
        -4.0,
        -4.0,
        -3.157_376_577_3,
        -0.485_249_995_8,
        1.847_732_470_6,
        1.847_732_470_6,
    ],
    coefs_high: &[
        -0.718_548_242_5,
        2.081_030_717_2,
        3.668_124_123_7,
        4.0,
        4.0,
        4.0,
    ],
};

/// The devices' of 48 nits. What goes in are the first one's results: at 0.18 × 2^±6.5, 0.18.
fn odt() -> &'static Spline {
    static ODT: std::sync::OnceLock<Spline> = std::sync::OnceLock::new();
    ODT.get_or_init(|| {
        let at = |stops: f64| RRT.at((0.18 * stops.exp2()).log10());
        Spline {
            low: [at(-6.5), 0.02f64.log10()],
            middle: [at(0.0), 4.8f64.log10()],
            high: [at(6.5), 48f64.log10()],
            slope_high: 0.04,
            coefs_low: &[
                -1.698_970_004_3,
                -1.698_970_004_3,
                -1.477_9,
                -1.229_1,
                -0.864_8,
                -0.448,
                0.005_18,
                0.451_108_033_4,
                0.911_374_441_4,
                0.911_374_441_4,
            ],
            coefs_high: &[
                0.515_438_696_5,
                0.847_043_778_3,
                1.135_8,
                1.380_2,
                1.519_7,
                1.598_5,
                1.646_7,
                1.674_609_135_7,
                1.687_873_339_0,
                1.687_873_339_0,
            ],
        }
    })
}

impl Spline {
    /// log10 of what comes out for log10 of what goes in.
    fn at(&self, x: f64) -> f64 {
        let piece = |from: f64, to: f64, coefs: &[f64]| {
            let pieces = coefs.len() - 3;
            let t = pieces as f64 * (x - from) / (to - from);
            let j = (t as usize).min(pieces - 1);
            let t = t - j as f64;
            let [a, b, c] = [coefs[j], coefs[j + 1], coefs[j + 2]];
            (0.5 * a - b + 0.5 * c) * t * t + (b - a) * t + 0.5 * (a + b)
        };
        if x <= self.low[0] {
            self.low[1]
        } else if x < self.middle[0] {
            piece(self.low[0], self.middle[0], self.coefs_low)
        } else if x < self.high[0] {
            piece(self.middle[0], self.high[0], self.coefs_high)
        } else {
            self.high[1] + (x - self.high[0]) * self.slope_high
        }
    }

    /// `at` in WGSL, as function `name`.
    fn wgsl(&self, name: &str) -> String {
        let list = |v: &[f64]| {
            let v: Vec<_> = v.iter().map(|v| format!("{v:?}")).collect();
            format!("array<f32, {}>({})", v.len(), v.join(", "))
        };
        let [low, middle, high] = [self.low, self.middle, self.high];
        let pieces = self.coefs_low.len() - 3;
        format!(
            "var<private> {name}_low: array<f32, {n}> = {};\n\
             var<private> {name}_high: array<f32, {n}> = {};\n\
             fn {name}(x: f32) -> f32 {{\n    \
                 if (x <= {:?}) {{ return {:?}; }}\n    \
                 if (x >= {:?}) {{ return {:?} + (x - {:?}) * {:?}; }}\n    \
                 let above = x >= {:?};\n    \
                 let t = {pieces}.0 * select((x - {:?}) / {:?}, (x - {:?}) / {:?}, above);\n    \
                 let j = min(i32(t), {});\n    \
                 let k = t - f32(j);\n    \
                 let a = select({name}_low[j], {name}_high[j], above);\n    \
                 let b = select({name}_low[j + 1], {name}_high[j + 1], above);\n    \
                 let c = select({name}_low[j + 2], {name}_high[j + 2], above);\n    \
                 return ((0.5 * a - b + 0.5 * c) * k + b - a) * k + 0.5 * (a + b);\n}}\n",
            list(self.coefs_low),
            list(self.coefs_high),
            low[0],
            low[1],
            high[0],
            high[1],
            high[0],
            self.slope_high,
            middle[0],
            low[0],
            middle[0] - low[0],
            middle[0],
            high[0] - middle[0],
            pieces - 1,
            n = self.coefs_low.len(),
        )
    }
}

/// The least the tone scale takes: half's smallest number.
const LEAST: f64 = 5.960_464_48e-8;

impl AcesOp {
    pub(crate) fn apply(self, rgb: [f64; 3]) -> [f64; 3] {
        match self {
            AcesOp::Look => look(rgb),
            AcesOp::Tone48 => rgb.map(|v| {
                let nits = 10f64.powf(odt().at(RRT.at(v.max(LEAST).log10())));
                (nits - BLACK) / (WHITE - BLACK)
            }),
        }
    }

    /// The step in WGSL: the functions, whose names begin with `name`, the last of them
    /// `name(v: vec3<f32>) -> vec3<f32>`.
    pub(crate) fn wgsl(self, name: &str) -> String {
        match self {
            AcesOp::Look => format!(
                "fn {name}(v: vec3<f32>) -> vec3<f32> {{
    let most = max(v.r, max(v.g, v.b));
    let least = min(v.r, min(v.g, v.b));
    let sat = (max(most, 1e-10) - max(least, 1e-10)) / max(most, 1e-2);
    let chroma = sqrt(max(v.b * (v.b - v.g) + v.g * (v.g - v.r) + v.r * (v.r - v.b), 0.0));
    let yc = (v.b + v.g + v.r + 1.75 * chroma) / 3.0;
    let x = (sat - 0.4) / 0.2;
    let t = max(1.0 - abs(x / 2.0), 0.0);
    let gain = {GLOW_GAIN:?} * (1.0 + sign(x) * (1.0 - t * t)) / 2.0;
    var glow = gain * ({GLOW_MID:?} / max(yc, 1e-10) - 0.5);
    if (yc <= {:?}) {{ glow = gain; }}
    if (yc >= {:?}) {{ glow = 0.0; }}
    var c = v * (1.0 + glow);
    // How near the hue is to red: a cubic B-spline over {RED_WIDTH:?} degrees.
    let hue = atan2(1.7320508 * (c.g - c.b), 2.0 * c.r - c.g - c.b) * 57.29577951;
    let near = select(0.0, abs(hue) * {:?}, most > least);
    var weight = 0.0;
    if (near < 1.0) {{
        weight = 1.5 * (2.0 / 3.0 - near * near + 0.5 * near * near * near);
    }} else if (near < 2.0) {{
        weight = 0.25 * (2.0 - near) * (2.0 - near) * (2.0 - near);
    }}
    c.r += weight * sat * ({RED_PIVOT:?} - c.r) * {:?};
    return c;
}}
",
                2.0 / 3.0 * GLOW_MID,
                2.0 * GLOW_MID,
                4.0 / RED_WIDTH,
                1.0 - RED_SCALE,
            ),
            AcesOp::Tone48 => {
                let (first, second) = (format!("{name}_rrt"), format!("{name}_odt"));
                format!(
                    "{}{}fn {name}(v: vec3<f32>) -> vec3<f32> {{
    let x = log(max(v, vec3<f32>({LEAST:?}))) / 2.302585093;
    let y = vec3<f32>({second}({first}(x.r)), {second}({first}(x.g)), {second}({first}(x.b)));
    return (exp(y * 2.302585093) - {BLACK:?}) / {:?};
}}
",
                    RRT.wgsl(&first),
                    odt().wgsl(&second),
                    WHITE - BLACK,
                )
            }
        }
    }
}

fn look(v: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = v;
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let saturation = (most.max(1e-10) - least.max(1e-10)) / most.max(1e-2);
    let chroma = (b * (b - g) + g * (g - r) + r * (r - b)).max(0.0).sqrt();
    let yc = (b + g + r + 1.75 * chroma) / 3.0;
    let x = (saturation - 0.4) / 0.2;
    let t = (1.0 - (x / 2.0).abs()).max(0.0);
    let sign = if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    };
    let gain = GLOW_GAIN * (1.0 + sign * (1.0 - t * t)) / 2.0;
    let glow = if yc <= 2.0 / 3.0 * GLOW_MID {
        gain
    } else if yc >= 2.0 * GLOW_MID {
        0.0
    } else {
        gain * (GLOW_MID / yc - 0.5)
    };
    let [r, g, b] = v.map(|v| v * (1.0 + glow));
    let hue = if most > least {
        (3f64.sqrt() * (g - b)).atan2(2.0 * r - g - b).to_degrees()
    } else {
        0.0
    };
    let near = hue.abs() * 4.0 / RED_WIDTH;
    let weight = 1.5
        * match near {
            n if n < 1.0 => 2.0 / 3.0 - n * n + 0.5 * n.powi(3),
            n if n < 2.0 => (2.0 - n).powi(3) / 6.0,
            _ => 0.0,
        };
    let red = r + weight * saturation * (RED_PIVOT - r) * (1.0 - RED_SCALE);
    [red, g, b]
}

/// Towards or away from grey of the same luminance, in ACEScg.
fn saturation(by: f64) -> ColorOp {
    let m: Mat3 = std::array::from_fn(|i| {
        std::array::from_fn(|j| (1.0 - by) * LUMINANCE[j] + if i == j { by } else { 0.0 })
    });
    ColorOp::Matrix(Affine {
        m,
        offset: [0.0; 3],
    })
}

/// What an output transform is for: a device of 48 nits (a cinema) or 100 (a monitor).
#[derive(Clone, Copy, Debug, Default)]
pub struct Device {
    /// It stands in a room, not in a dark cinema.
    pub dim: bool,
    /// Only colours of these primaries.
    pub limit: Option<Chromaticities>,
    /// The scene's white, warmer than the display's, stays what it is ("D60 simulation"):
    /// everything is as much darker as makes room for it.
    pub own_white: Option<f64>,
}

/// ACES2065-1 → light of the display as CIE XYZ (D65), white 1: the Reference Rendering
/// Transform and the Output Device Transform of `device`.
pub fn output(device: Device) -> ColorTransform {
    use crate::ocio::builtin::{ap_to_xyz, ap0_to_ap1, xyz_to};
    let clamp = |max: f64| ColorOp::Clamp { min: 0.0, max };
    let mut ops = vec![
        ColorOp::Aces(AcesOp::Look),
        clamp(f64::INFINITY),
        ap0_to_ap1(),
        clamp(f64::INFINITY),
        saturation(RRT_SATURATION),
        ColorOp::Aces(AcesOp::Tone48),
    ];
    if let Some(by) = device.own_white {
        ops.push(ColorOp::Clamp {
            min: f64::NEG_INFINITY,
            max: 1.0,
        });
        ops.push(ColorOp::Matrix(Affine {
            m: diag([by; 3]),
            offset: [0.0; 3],
        }));
    }
    if device.dim {
        ops.push(ColorOp::LuminanceGamma(LuminanceGammaOp {
            weights: LUMINANCE,
            gamma: DIM_GAMMA,
        }));
        ops.push(saturation(DIM_SATURATION));
    }
    let primaries = &Chromaticities::ACES_AP1;
    ops.push(match device.own_white {
        Some(_) => ColorOp::Matrix(Affine::from_mat3(primaries.rgb_to_xyz())),
        None => ap_to_xyz(primaries),
    });
    if let Some(primaries) = device.limit {
        let to = xyz_to(&primaries);
        let back = to.inverse().expect("primaries that are a triangle");
        ops.extend([to, clamp(1.0), back]);
    }
    ColorTransform::from_ops(ops)
}
