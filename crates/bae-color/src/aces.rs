//! The Academy's output transforms of ACES 1.x: from light of the scene (ACES2065-1) to that of
//! a display, with the tone scale and the colour changes everybody calls "the ACES look". The
//! constants and steps are those of the Academy's reference code (aces-dev 1.2, Reference
//! Rendering Transform and Output Device Transforms), which OpenColorIO's built-in transforms
//! `ACES-OUTPUT - …_1.0` and `_1.1` follow.

use std::borrow::Cow;
use std::sync::OnceLock;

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
    /// The tone scale of a brighter device, to light from 0 to 1, in ACEScg.
    Tone(Bright),
    /// White a little lower, for a display whose own white is not the scene's: from
    /// `1 - 0.5` on numbers bend towards this many thousandths, and end there.
    RollWhite(u16),
    /// The Reference Gamut Compression of ACES 1.3: colours outside ACEScg come inside, those
    /// near its edge make room; in ACEScg.
    GamutCompress,
}

/// The devices of the output transforms of ACES 1.1 that are brighter than 100 nits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bright {
    /// A cinema of 108 nits.
    Nits108,
    Nits1000,
    Nits2000,
    Nits4000,
}

impl Bright {
    /// The light of middle grey and of white.
    fn nits(self) -> (f64, f64) {
        match self {
            Bright::Nits108 => (7.2, 108.0),
            Bright::Nits1000 => (15.0, 1000.0),
            Bright::Nits2000 => (15.0, 2000.0),
            Bright::Nits4000 => (15.0, 4000.0),
        }
    }

    /// Light of white, in what `output` counts in: 100 nits.
    pub fn white(self) -> f64 {
        self.nits().1 / 100.0
    }
}

/// Black of [`Bright`] devices, in nits.
const DEEP: f64 = 0.0001;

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
    coefs_low: Cow<'static, [f64]>,
    coefs_high: Cow<'static, [f64]>,
}

/// The Reference Rendering Transform's.
const RRT: Spline = Spline {
    // 0.18 × 2^-15 → 0.0001, 0.18 → 4.8, 0.18 × 2^18 → 10000.
    low: [-5.260_177_429_853_1, -4.0],
    middle: [-0.744_727_494_896_694, 0.681_241_237_375_587],
    high: [4.673_812_427_050_971, 4.0],
    slope_high: 0.0,
    coefs_low: Cow::Borrowed(&[
        -4.0,
        -4.0,
        -3.157_376_577_3,
        -0.485_249_995_8,
        1.847_732_470_6,
        1.847_732_470_6,
    ]),
    coefs_high: Cow::Borrowed(&[
        -0.718_548_242_5,
        2.081_030_717_2,
        3.668_124_123_7,
        4.0,
        4.0,
        4.0,
    ]),
};

/// The devices' of 48 nits. What goes in are the first one's results: at 0.18 × 2^±6.5, 0.18.
fn odt() -> &'static Spline {
    static ODT: OnceLock<Spline> = OnceLock::new();
    ODT.get_or_init(|| {
        let at = |stops: f64| RRT.at((0.18 * stops.exp2()).log10());
        Spline {
            low: [at(-6.5), 0.02f64.log10()],
            middle: [at(0.0), 4.8f64.log10()],
            high: [at(6.5), 48f64.log10()],
            slope_high: 0.04,
            coefs_low: Cow::Borrowed(&[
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
            ]),
            coefs_high: Cow::Borrowed(&[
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
            ]),
        }
    })
}

/// The one of a brighter device, made as the Academy's Single Stage Tone Scale is.
fn single(device: Bright) -> &'static Spline {
    static ALL: [OnceLock<Spline>; 4] = [const { OnceLock::new() }; 4];
    ALL[device as usize].get_or_init(|| {
        let (middle, white) = device.nits();
        let plain = Spline::single(white, 0.0);
        // As many stops brighter or darker as put 0.18 at the device's middle grey.
        let (mut low, mut high) = (plain.low[0], plain.high[0]);
        for _ in 0..80 {
            let half = 0.5 * (low + high);
            match plain.at(half) < middle.log10() {
                true => low = half,
                false => high = half,
            }
        }
        Spline::single(white, 0.5 * (low + high) - 0.18f64.log10())
    })
}

/// From `(x, y)` to `(x, y)`, straight, and no further.
fn between([(from, low), (to, high)]: [(f64, f64); 2], x: f64) -> f64 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    low + t * (high - low)
}

impl Spline {
    /// From [`DEEP`] to `white` nits with 0.18 at 4.8, everything `shift` further down in log10.
    fn single(white: f64, shift: f64) -> Self {
        let (deep, white) = (DEEP.log10(), white.log10());
        let grey = 0.18f64.log10();
        let stops = [-15.0, between([(48f64.log10(), 6.5), (4.0, 18.0)], white)];
        let [low, high] = stops.map(|s: f64| grey + s * 2f64.log10());
        let (middle, slope) = (4.8f64.log10(), 1.55);
        // Two coefficients around each end make it pass there with the slope it has.
        let around =
            |y: f64, slope: f64, step: f64| [y - 0.5 * slope * step, y + 0.5 * slope * step];
        let below = {
            let step = (grey - low) / 3.0;
            let bend = between([(-15.0, 0.18), (-6.5, 0.35)], stops[0]);
            let ([a, b], [d, e]) = (around(deep, 0.0, step), around(middle, slope, step));
            vec![a, b, deep + bend * (middle - deep), d, e, e]
        };
        let above = {
            let step = (high - grey) / 3.0;
            let bend = between([(6.5, 0.89), (18.0, 0.90)], stops[1]);
            let ([a, b], [d, e]) = (around(middle, slope, step), around(white, 0.0, step));
            vec![a, b, middle + bend * (white - middle), d, e, e]
        };
        Spline {
            low: [low - shift, deep],
            middle: [grey - shift, middle],
            high: [high - shift, white],
            slope_high: 0.0,
            coefs_low: below.into(),
            coefs_high: above.into(),
        }
    }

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
            piece(self.low[0], self.middle[0], &self.coefs_low)
        } else if x < self.high[0] {
            piece(self.middle[0], self.high[0], &self.coefs_high)
        } else {
            self.high[1] + (x - self.high[0]) * self.slope_high
        }
    }

    /// log10 of what goes in where `y` comes out ([`Self::at`]); the ends' beyond them.
    fn back(&self, y: f64) -> f64 {
        let piece = |from: f64, to: f64, coefs: &[f64]| {
            let pieces = coefs.len() - 3;
            let ends = |j: usize| 0.5 * (coefs[j] + coefs[j + 1]);
            let j = (1..pieces).find(|j| y < ends(*j)).unwrap_or(pieces) - 1;
            let [a, b, c] = [coefs[j], coefs[j + 1], coefs[j + 2]];
            let (a, b, c) = (0.5 * a - b + 0.5 * c, b - a, ends(j) - y);
            let t = 2.0 * c / (-b - (b * b - 4.0 * a * c).max(0.0).sqrt());
            from + (j as f64 + t) * (to - from) / pieces as f64
        };
        if y <= self.low[1] {
            self.low[0]
        } else if y >= self.high[1] {
            self.high[0]
        } else if y < self.middle[1] {
            piece(self.low[0], self.middle[0], &self.coefs_low)
        } else {
            piece(self.middle[0], self.high[0], &self.coefs_high)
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
            list(&self.coefs_low),
            list(&self.coefs_high),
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
            AcesOp::Tone(device) => {
                let (scale, white) = (single(device), device.nits().1);
                rgb.map(|v| {
                    let nits = 10f64.powf(scale.at(v.max(LEAST).log10()));
                    (nits - DEEP) / (white - DEEP)
                })
            }
            AcesOp::RollWhite(white) => {
                let [a, b, c] = roll(white);
                rgb.map(|v| {
                    let t = (1.0 - v) / ROLL;
                    let out = match t {
                        t if t < 0.0 => t * b + c,
                        t if t > 1.0 => -v,
                        t => (t * a + b) * t + c,
                    };
                    (-out).min(f64::from(white) / 1000.0)
                })
            }
            AcesOp::GamutCompress => {
                let most = rgb[0].max(rgb[1]).max(rgb[2]);
                if most == 0.0 {
                    return rgb;
                }
                std::array::from_fn(|c| {
                    let (from, scale) = (GAMUT_FROM[c], gamut_scale(c));
                    let far = (most - rgb[c]) / most.abs();
                    if far < from {
                        return rgb[c];
                    }
                    let n = (far - from) / scale;
                    let near =
                        from + scale * n / (1.0 + n.powf(GAMUT_POWER)).powf(1.0 / GAMUT_POWER);
                    most - near * most.abs()
                })
            }
        }
    }

    /// The name of its function.
    pub(crate) fn name(self) -> String {
        match self {
            AcesOp::Look => "aces_look".into(),
            AcesOp::Tone48 => "aces_tone48".into(),
            AcesOp::Tone(device) => format!("aces_tone{}", device.nits().1),
            AcesOp::RollWhite(white) => format!("aces_roll{white}"),
            AcesOp::GamutCompress => "aces_gamut".into(),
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
            AcesOp::Tone(device) => {
                let scale = format!("{name}_scale");
                format!(
                    "{}fn {name}(v: vec3<f32>) -> vec3<f32> {{
    let x = log(max(v, vec3<f32>({LEAST:?}))) / 2.302585093;
    let y = vec3<f32>({scale}(x.r), {scale}(x.g), {scale}(x.b));
    return (exp(y * 2.302585093) - {DEEP:?}) / {:?};
}}
",
                    single(device).wgsl(&scale),
                    device.nits().1 - DEEP,
                )
            }
            AcesOp::GamutCompress => {
                let [a, b, c] = [0, 1, 2].map(gamut_scale);
                let [x, y, z] = GAMUT_FROM;
                format!(
                    "fn {name}(v: vec3<f32>) -> vec3<f32> {{
    let most = max(v.r, max(v.g, v.b));
    if (most == 0.0) {{ return v; }}
    let start = vec3<f32>({x:?}, {y:?}, {z:?});
    let scale = vec3<f32>({a:?}, {b:?}, {c:?});
    let far = (most - v) / abs(most);
    let n = max(far - start, vec3<f32>(0.0)) / scale;
    let near = start + scale * n / pow(1.0 + pow(n, vec3<f32>({GAMUT_POWER:?})), vec3<f32>({:?}));
    return select(most - near * abs(most), v, far < start);
}}
",
                    1.0 / GAMUT_POWER,
                )
            }
            AcesOp::RollWhite(white) => {
                let [a, b, c] = roll(white);
                format!(
                    "fn {name}(v: vec3<f32>) -> vec3<f32> {{
    let t = (1.0 - v) / {ROLL:?};
    let bent = -((t * {a:?} + {b:?}) * t + {c:?});
    let all = select(select(bent, v, t > vec3<f32>(1.0)), -(t * {b:?} + {c:?}), t < vec3<f32>(0.0));
    return min(all, vec3<f32>({:?}));
}}
",
                    f64::from(white) / 1000.0,
                )
            }
        }
    }
}

/// [`AcesOp::GamutCompress`]: how far from grey (0) a red, a green and a blue begin to come
/// nearer, and how far away the one is that lands on the edge (1).
const GAMUT_FROM: [f64; 3] = [0.815, 0.803, 0.880];
const GAMUT_LIMIT: [f64; 3] = [1.147, 1.264, 1.312];
const GAMUT_POWER: f64 = 1.2;

fn gamut_scale(channel: usize) -> f64 {
    let (from, limit) = (GAMUT_FROM[channel], GAMUT_LIMIT[channel]);
    let edge = ((1.0 - from) / (limit - from)).powf(-GAMUT_POWER) - 1.0;
    (limit - from) / edge.powf(1.0 / GAMUT_POWER)
}

/// How far below 1 [`AcesOp::RollWhite`] begins.
const ROLL: f64 = 0.5;

/// The parabola of [`AcesOp::RollWhite`].
fn roll(white: u16) -> [f64; 3] {
    let (y0, y1) = (-f64::from(white) / 1000.0, ROLL - 1.0);
    [y0 - y1 + ROLL, 2.0 * (y1 - y0) - ROLL, y0]
}

/// What the glow of a colour goes by, and its gain at the most.
fn glow_of(v: [f64; 3]) -> (f64, f64) {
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
    (yc, GLOW_GAIN * (1.0 + sign * (1.0 - t * t)) / 2.0)
}

/// How near a hue (in degrees) is to red.
fn red_weight(hue: f64) -> f64 {
    let near = hue.abs() * 4.0 / RED_WIDTH;
    1.5 * match near {
        n if n < 1.0 => 2.0 / 3.0 - n * n + 0.5 * n.powi(3),
        n if n < 2.0 => (2.0 - n).powi(3) / 6.0,
        _ => 0.0,
    }
}

fn look(v: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = v;
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let saturation = (most.max(1e-10) - least.max(1e-10)) / most.max(1e-2);
    let (yc, gain) = glow_of(v);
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
    let red = r + red_weight(hue) * saturation * (RED_PIVOT - r) * (1.0 - RED_SCALE);
    [red, g, b]
}

/// [`look`] undone, as the Academy's inverse transforms do: exactly for the reds, nearly for the
/// glow.
fn unlook(v: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = v;
    let varied = r.max(g).max(b) > r.min(g).min(b);
    let hue = match varied {
        true => (3f64.sqrt() * (g - b)).atan2(2.0 * r - g - b).to_degrees(),
        false => 0.0,
    };
    let by = red_weight(hue) * (1.0 - RED_SCALE);
    let least = if hue < 0.0 { g } else { b };
    let (a, c) = (by - 1.0, by * RED_PIVOT * least);
    let half = r - by * (RED_PIVOT + least);
    let r = (-half - (half * half - 4.0 * a * c).max(0.0).sqrt()) / (2.0 * a);
    let (yc, gain) = glow_of([r, g, b]);
    let glow = if yc <= (1.0 + gain) * 2.0 / 3.0 * GLOW_MID {
        -gain / (1.0 + gain)
    } else if yc >= 2.0 * GLOW_MID {
        0.0
    } else {
        gain * (GLOW_MID / yc - 0.5) / (gain / 2.0 - 1.0)
    };
    [r, g, b].map(|v| v * (1.0 + glow))
}

/// Light of the display as CIE XYZ (D65) → ACES2065-1: what `output` of `device` makes of it,
/// where it is one of the colours it makes.
pub(crate) fn undone(device: Device, xyz: [f64; 3]) -> [f64; 3] {
    let back = |op: ColorOp, v: [f64; 3]| op.inverse().map_or(v, |op| op.apply(v));
    let mut v = xyz;
    if let Some(device) = device.bright {
        v = v.map(|v| v / device.white());
    }
    v = back(to_display(device), v);
    if device.dim {
        v = back(saturation(DIM_SATURATION), v);
        v = back(dimmed(), v);
    }
    if let Some(by) = device.own_white {
        v = v.map(|v| v / by);
    }
    if let Some(white) = device.roll {
        let ([a, b, c], white) = (roll(white), f64::from(white) / 1000.0);
        v = v.map(|v| match v {
            v if v > white => 1.0,
            v if v < 1.0 - ROLL => v,
            v => {
                let c = c + v;
                1.0 - 2.0 * c / (-b - (b * b - 4.0 * a * c).max(0.0).sqrt()) * ROLL
            }
        });
    }
    v = v.map(|v| match device.bright {
        Some(device) => {
            let nits = v * (device.nits().1 - DEEP) + DEEP;
            10f64.powf(single(device).back(nits.max(1e-10).log10()))
        }
        None => {
            let nits = v * (WHITE - BLACK) + BLACK;
            10f64.powf(RRT.back(odt().back(nits.max(1e-10).log10())))
        }
    });
    v = back(saturation(RRT_SATURATION), v).map(|v| v.max(0.0));
    v = back(crate::ocio::builtin::ap0_to_ap1(), v).map(|v| v.max(0.0));
    unlook(v)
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

/// What an output transform is for: a device of 48 nits (a cinema), 100 (a monitor) or more.
#[derive(Clone, Copy, Debug, Default)]
pub struct Device {
    /// It is brighter than 100 nits.
    pub bright: Option<Bright>,
    /// It stands in a room, not in a dark cinema.
    pub dim: bool,
    /// Only colours of these primaries.
    pub limit: Option<Chromaticities>,
    /// The scene's white, warmer than the display's, stays what it is ("D60 simulation"):
    /// everything is as much darker as makes room for it.
    pub own_white: Option<f64>,
    /// White is lowered first ([`AcesOp::RollWhite`]).
    pub roll: Option<u16>,
    /// The scene's white is not made the display's: XYZ under it.
    pub scene_white: bool,
}

/// For a room that is not dark.
fn dimmed() -> ColorOp {
    ColorOp::LuminanceGamma(LuminanceGammaOp {
        weights: LUMINANCE,
        gamma: DIM_GAMMA,
        least: 0.0,
    })
}

/// ACEScg → CIE XYZ under the display's white, or the scene's.
fn to_display(device: Device) -> ColorOp {
    let primaries = &Chromaticities::ACES_AP1;
    match device.scene_white {
        true => ColorOp::Matrix(Affine::from_mat3(primaries.rgb_to_xyz())),
        false => crate::ocio::builtin::ap_to_xyz(primaries),
    }
}

impl Device {
    /// A projector whose white is DCI's, with the scene's white as it is.
    pub const DCI_D60: Device = Device {
        dim: false,
        bright: None,
        limit: None,
        roll: Some(918),
        own_white: Some(0.96),
        scene_white: true,
    };
    /// The same with a white of D65.
    pub const DCI_D65: Device = Device {
        roll: Some(908),
        own_white: Some(0.9575),
        scene_white: false,
        ..Self::DCI_D60
    };
}

/// ACES2065-1 → light of the display as CIE XYZ (D65), 1 the white of a cinema or a monitor and
/// 100 nits of what is brighter: the Reference Rendering
/// Transform and the Output Device Transform of `device`.
pub fn output(device: Device) -> ColorTransform {
    use crate::ocio::builtin::ap0_to_ap1;
    let clamp = |max: f64| ColorOp::Clamp { min: 0.0, max };
    let mut ops = vec![
        ColorOp::Aces(AcesOp::Look),
        clamp(f64::INFINITY),
        ap0_to_ap1(),
        clamp(f64::INFINITY),
        saturation(RRT_SATURATION),
        ColorOp::Aces(device.bright.map_or(AcesOp::Tone48, AcesOp::Tone)),
    ];
    ops.extend(device.roll.map(|to| ColorOp::Aces(AcesOp::RollWhite(to))));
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
        ops.push(dimmed());
        ops.push(saturation(DIM_SATURATION));
    }
    // Of the bright ones the colours are limited under the scene's white.
    let limited_first = device.bright.is_some();
    let scene = Device {
        scene_white: device.scene_white || limited_first,
        ..device
    };
    ops.push(to_display(scene));
    if let Some(primaries) = device.limit {
        let to = ColorOp::Matrix(Affine::from_mat3(primaries.xyz_to_rgb()));
        let back = to.inverse().expect("primaries that are a triangle");
        ops.extend([to, clamp(1.0), back]);
    }
    if limited_first {
        let back = to_display(scene)
            .inverse()
            .expect("primaries that are a triangle");
        ops.extend([back, to_display(device)]);
    }
    if let Some(device) = device.bright {
        ops.push(ColorOp::Matrix(Affine {
            m: diag([device.white(); 3]),
            offset: [0.0; 3],
        }));
    }
    ColorTransform::from_ops(ops)
}
