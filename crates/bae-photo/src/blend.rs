//! How a layer's colors blend with what is below: Photoshop's 27 modes, as measured
//! (`docs/reference/ps/interaction/blend-modes.md`, `docs/spec/photo-model.md` §8).

use bae_model::schema::photo::PHOTO_BLEND;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Mode {
    /// Of groups: what is in them blends with what is below the group.
    PassThrough,
    #[default]
    Normal,
    Dissolve,
    Darken,
    Multiply,
    ColorBurn,
    LinearBurn,
    DarkerColor,
    Lighten,
    Screen,
    ColorDodge,
    LinearDodge,
    LighterColor,
    Overlay,
    SoftLight,
    HardLight,
    VividLight,
    LinearLight,
    PinLight,
    HardMix,
    Difference,
    Exclusion,
    Subtract,
    Divide,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl Mode {
    /// In the order of [`PHOTO_BLEND`].
    const ALL: [Mode; 28] = [
        Mode::PassThrough,
        Mode::Normal,
        Mode::Dissolve,
        Mode::Darken,
        Mode::Multiply,
        Mode::ColorBurn,
        Mode::LinearBurn,
        Mode::DarkerColor,
        Mode::Lighten,
        Mode::Screen,
        Mode::ColorDodge,
        Mode::LinearDodge,
        Mode::LighterColor,
        Mode::Overlay,
        Mode::SoftLight,
        Mode::HardLight,
        Mode::VividLight,
        Mode::LinearLight,
        Mode::PinLight,
        Mode::HardMix,
        Mode::Difference,
        Mode::Exclusion,
        Mode::Subtract,
        Mode::Divide,
        Mode::Hue,
        Mode::Saturation,
        Mode::Color,
        Mode::Luminosity,
    ];

    pub fn parse(token: &str) -> Option<Self> {
        let at = PHOTO_BLEND.iter().position(|t| *t == token)?;
        Self::ALL.get(at).copied()
    }

    /// Of these eight half the fill is something else than half the opacity (of Difference in 8
    /// bits only).
    pub fn is_special(self, levels: f32) -> bool {
        if self == Mode::Difference {
            return levels == 255.0;
        }
        matches!(
            self,
            Mode::ColorBurn
                | Mode::LinearBurn
                | Mode::ColorDodge
                | Mode::LinearDodge
                | Mode::VividLight
                | Mode::LinearLight
                | Mode::HardMix
        )
    }
}

type Rgb = [f32; 3];

fn luma(c: Rgb) -> f32 {
    c[0] * 0.30 + c[1] * 0.59 + c[2] * 0.11
}

fn least(c: Rgb) -> f32 {
    c[0].min(c[1]).min(c[2])
}

fn most(c: Rgb) -> f32 {
    c[0].max(c[1]).max(c[2])
}

fn with_saturation(c: Rgb, to: f32) -> Rgb {
    let (lo, range) = (least(c), most(c) - least(c));
    match range > 0.0 {
        true => c.map(|v| (v - lo) * (to / range)),
        false => [0.0; 3],
    }
}

/// `levels`: of a channel; 0: it is a float, and nothing is cut off.
fn with_luma(c: Rgb, light: f32, levels: f32) -> Rgb {
    let by = light - luma(c);
    let mut v = c.map(|v| v + by);
    if levels == 0.0 {
        return v;
    }
    let (lo, hi) = (least(v), most(v));
    if lo < 0.0 && light > lo {
        v = v.map(|v| light + (v - light) * (light / (light - lo)));
    }
    if hi > 1.0 && hi > light {
        v = v.map(|v| light + (v - light) * ((1.0 - light) / (hi - light)));
    }
    v
}

/// As near to black or white, a color is that. Where white is burnt with black a hair decides
/// between the two, and a color that was put together of several is off by one: less than a step of
/// 16 bits, more than what is lost on the way. (`screen.wgsl` has the same, or whole areas would be
/// others on the graphics card.)
const HAIR: f32 = 4e-6;
/// And what lies in the middle of two steps is the upper one.
const HALF: f32 = 0.502;

fn burn(b: f32, s: f32) -> f32 {
    match (b >= 1.0 - HAIR, s <= HAIR) {
        (true, _) => 1.0,
        (_, true) => 0.0,
        _ => 1.0 - ((1.0 - b) / s).min(1.0),
    }
}

fn dodge(b: f32, s: f32) -> f32 {
    1.0 - burn(1.0 - b, 1.0 - s)
}

fn hard(b: f32, s: f32) -> f32 {
    match s <= 0.5 {
        true => 2.0 * b * s,
        false => 1.0 - 2.0 * (1.0 - b) * (1.0 - s),
    }
}

fn soft(b: f32, s: f32) -> f32 {
    if s <= 0.5 {
        return b - (1.0 - 2.0 * s) * b * (1.0 - b);
    }
    let d = match b <= 0.25 {
        true => ((16.0 * b - 12.0) * b + 4.0) * b,
        false => b.sqrt(),
    };
    b + (2.0 * s - 1.0) * (d - b)
}

/// What a channel is counted in: of 16 bits, 32768.
fn steps(levels: f32) -> f32 {
    if levels > 255.0 { 32768.0 } else { levels }
}

/// How light Darker and Lighter Color find a color.
fn tone(c: Rgb, levels: f32) -> f32 {
    let steps = steps(levels);
    match steps > 0.0 {
        true => (luma(c) * steps + HALF).floor(),
        false => luma(c),
    }
}

/// The color where both are, straight: `s` on `b`. `levels`: the values of a channel less one (255,
/// 65535), 0 in 32-bit documents.
pub fn blend(mode: Mode, b: Rgb, s: Rgb, levels: f32) -> Rgb {
    let each = |f: fn(f32, f32) -> f32| [f(b[0], s[0]), f(b[1], s[1]), f(b[2], s[2])];
    let out = match mode {
        Mode::PassThrough | Mode::Normal | Mode::Dissolve => return s,
        Mode::Darken => each(f32::min),
        Mode::Multiply => each(|b, s| b * s),
        Mode::ColorBurn => each(burn),
        Mode::LinearBurn => each(|b, s| b + s - 1.0),
        Mode::DarkerColor => {
            return if tone(s, levels) < tone(b, levels) {
                s
            } else {
                b
            };
        }
        Mode::Lighten => each(f32::max),
        Mode::Screen => each(|b, s| b + s - b * s),
        Mode::ColorDodge => each(dodge),
        Mode::LinearDodge => each(|b, s| b + s),
        Mode::LighterColor => {
            return if tone(s, levels) > tone(b, levels) {
                s
            } else {
                b
            };
        }
        Mode::Overlay => each(|b, s| hard(s, b)),
        Mode::SoftLight => each(soft),
        Mode::HardLight => each(hard),
        // (Black on white is black here, and white on black white: other than Burn and Dodge.)
        Mode::VividLight => each(|b, s| match s {
            _ if s <= HAIR => 0.0,
            _ if s >= 1.0 - HAIR => 1.0,
            _ if s <= 0.5 => burn(b, 2.0 * s),
            _ => dodge(b, 2.0 * s - 1.0),
        }),
        Mode::LinearLight => each(|b, s| b + 2.0 * s - 1.0),
        Mode::PinLight => each(|b, s| match s <= 0.5 {
            true => b.min(2.0 * s),
            false => b.max(2.0 * s - 1.0),
        }),
        // (Exactly one together: it is one only if less than half of it is the upper one's.)
        Mode::HardMix => {
            let sum = |i: usize| {
                let steps = steps(levels);
                let [b, s] = [b[i], s[i]].map(|v| match steps > 0.0 {
                    true => (v * steps + HALF).floor() / steps,
                    false => v,
                });
                let more = b + s - 1.0;
                f32::from(u8::from(more > 1e-6 || more > -1e-6 && s < 0.5))
            };
            [sum(0), sum(1), sum(2)]
        }
        Mode::Difference => each(|b, s| (b - s).abs()),
        Mode::Exclusion => each(|b, s| b + s - 2.0 * b * s),
        Mode::Subtract => each(|b, s| b - s),
        Mode::Divide => each(|b, s| match s > HAIR {
            true => b / s,
            false => f32::from(u8::from(b > HAIR)),
        }),
        Mode::Hue => with_luma(with_saturation(s, most(b) - least(b)), luma(b), levels),
        Mode::Saturation => with_luma(with_saturation(b, most(s) - least(s)), luma(b), levels),
        Mode::Color => with_luma(s, luma(b), levels),
        Mode::Luminosity => with_luma(b, luma(s), levels),
    };
    fit(out, levels)
}

fn fit(c: Rgb, levels: f32) -> Rgb {
    match levels > 0.0 {
        true => c.map(|v| v.clamp(0.0, 1.0)),
        false => c,
    }
}

/// [`blend`] of the eight special modes with less than all of the fill, `a`.
pub fn blend_filled(mode: Mode, b: Rgb, s: Rgb, a: f32, levels: f32) -> Rgb {
    const LEAST: f32 = 1e-6;
    if a >= 1.0 || !mode.is_special(levels) {
        return blend(mode, b, s, levels);
    }
    let darker = |b: f32, by: f32| match b >= 1.0 - HAIR {
        true => 1.0,
        false => 1.0 - (1.0 - b) / by.max(LEAST),
    };
    let lighter = |b: f32, by: f32| match b <= HAIR {
        true => 0.0,
        false => b / by.max(LEAST),
    };
    let one = |b: f32, s: f32| match mode {
        Mode::ColorBurn => darker(b, 1.0 - a + a * s),
        Mode::LinearBurn => b + a * s - a,
        Mode::ColorDodge => lighter(b, 1.0 - a * s),
        Mode::LinearDodge => b + a * s,
        Mode::VividLight if s <= 0.5 => darker(b, 1.0 - a + 2.0 * a * s),
        Mode::VividLight => lighter(b, 1.0 - a * (2.0 * s - 1.0)),
        Mode::LinearLight => b + a * (2.0 * s - 1.0),
        Mode::HardMix => ((b + a * s - a) / (1.0 - a).max(LEAST)).clamp(0.0, 1.0),
        _ => (b - a * s).abs(),
    };
    fit([one(b[0], s[0]), one(b[1], s[1]), one(b[2], s[2])], levels)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names of the columns there.
    const COLUMNS: [(&str, Mode); 26] = [
        ("NORMAL", Mode::Normal),
        ("DARKEN", Mode::Darken),
        ("MULTIPLY", Mode::Multiply),
        ("COLORBURN", Mode::ColorBurn),
        ("LINEARBURN", Mode::LinearBurn),
        ("DARKERCOLOR", Mode::DarkerColor),
        ("LIGHTEN", Mode::Lighten),
        ("SCREEN", Mode::Screen),
        ("COLORDODGE", Mode::ColorDodge),
        ("LINEARDODGE", Mode::LinearDodge),
        ("LIGHTERCOLOR", Mode::LighterColor),
        ("OVERLAY", Mode::Overlay),
        ("SOFTLIGHT", Mode::SoftLight),
        ("HARDLIGHT", Mode::HardLight),
        ("VIVIDLIGHT", Mode::VividLight),
        ("LINEARLIGHT", Mode::LinearLight),
        ("PINLIGHT", Mode::PinLight),
        ("HARDMIX", Mode::HardMix),
        ("DIFFERENCE", Mode::Difference),
        ("EXCLUSION", Mode::Exclusion),
        ("SUBTRACT", Mode::Subtract),
        ("DIVIDE", Mode::Divide),
        ("HUE", Mode::Hue),
        ("SATURATION", Mode::Saturation),
        ("COLORBLEND", Mode::Color),
        ("LUMINOSITY", Mode::Luminosity),
    ];

    /// Against 1156 pixels of each mode that Photoshop 27.3.1 gave.
    #[test]
    fn colors_blend_as_in_photoshop() {
        let folder = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../docs/reference/ps/interaction/"
        );
        let half = 128.0 / 255.0;
        let mut wrong = Vec::new();
        // The largest difference of each kind of document, in levels of 8 bits.
        let mut largest = Vec::new();
        for (format, top, levels) in [
            ("rgb8", 255.0, 255.0),
            ("rgb16", 65535.0, 65535.0),
            ("rgb32", 1.0, 0.0),
        ] {
            for (kind, fill, opacity) in [
                ("full", 1.0, 1.0),
                ("fill", half, 1.0),
                ("opacity", 1.0, half),
            ] {
                let path = format!("{folder}blend-{format}-{kind}.csv");
                let text = std::fs::read_to_string(&path).unwrap();
                let mut lines = text.lines();
                let head: Vec<&str> = lines.next().unwrap().split(',').collect();
                let column = |name: &str| head.iter().position(|h| *h == name);
                let rgb = |cell: &str| -> Option<Rgb> {
                    let all: Vec<f32> = cell.split('/').filter_map(|v| v.parse().ok()).collect();
                    (all.len() == 3).then(|| [all[0], all[1], all[2]].map(|v| v / top))
                };
                let rows: Vec<Vec<&str>> = lines.map(|l| l.split(',').collect()).collect();
                assert_eq!(rows.len(), 1156, "{path}");
                let mut group = (0.0f32, "");
                for (name, mode) in COLUMNS {
                    let Some(at) = column(name) else { continue };
                    let (mut worst, mut off) = (0.0f32, 0);
                    for row in &rows {
                        let (Some(b), Some(s), Some(want)) =
                            (rgb(row[2]), rgb(row[3]), rgb(row[at]))
                        else {
                            continue;
                        };
                        // (What is divided by nothing is a very large number there.)
                        if want.iter().any(|v| v.abs() > 100.0) {
                            continue;
                        }
                        let own = mode.is_special(levels) && fill < 1.0;
                        let mixed = match own {
                            true => blend_filled(mode, b, s, fill, levels),
                            false => blend(mode, b, s, levels),
                        };
                        let part = if own { opacity } else { fill * opacity };
                        for i in 0..3 {
                            let got = b[i] + (mixed[i] - b[i]) * part;
                            let d = (got - want[i]).abs() * 255.0;
                            worst = worst.max(d);
                            off += usize::from(d > 2.5);
                        }
                    }
                    // (Darker and Lighter Color: two of the pixels are as light as each other.)
                    let few = matches!(mode, Mode::DarkerColor | Mode::LighterColor) && off <= 6;
                    if off > 0 && !few {
                        wrong.push(format!("{format} {kind} {name}: {worst:.2}, {off} values"));
                    } else if !few && worst > group.0 {
                        group = (worst, name);
                    }
                }
                largest.push(format!("{format} {kind}: {:.2} ({})", group.0, group.1));
            }
        }
        println!("{largest:#?}");
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn every_mode_has_its_name() {
        assert_eq!(Mode::parse("pass_through"), Some(Mode::PassThrough));
        assert_eq!(Mode::parse("luminosity"), Some(Mode::Luminosity));
        assert_eq!(Mode::parse("linear_dodge"), Some(Mode::LinearDodge));
        assert!(PHOTO_BLEND.iter().all(|t| Mode::parse(t).is_some()));
        assert_eq!(PHOTO_BLEND.len(), Mode::ALL.len());
    }
}
