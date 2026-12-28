//! Effects that need no more of a shape or text than its own pixels: the
//! render graph draws them there instead of on the whole composition
//! ([`Effect::ink_output`]).

use std::sync::Arc;

use glam::DVec2;

use bae_model::{EffectDef, Time};
use bae_render::effect::{Colors, LayerDependency, MaskSelect, Range, Transparency};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderEffect, RenderError};

use crate::categories::distort;
use crate::effects::color::{arbitrary_map, levels};
use crate::params::Params;

/// Effects that leave transparent pixels transparent and read no further than
/// their margins (or the whole picture, for its colours only). The ones that
/// blur or move the picture say so themselves
/// ([`Effect::filters_transformed_vectors`]). `tests/ink.rs` checks each.
const FROM_INK: &[&str] = &[
    // Blur & Sharpen
    "ADBE Bilateral",
    "ADBE Reduce Interlace Flicker",
    "ADBE Sharpen",
    "ADBE Smart Blur",
    // Channel
    "ADBE Arithmetic",
    "ADBE Invert",
    "ADBE Minimax",
    "ADBE Remove Color Matting",
    "ADBE Shift Channels",
    // Color Correction
    "ADBE Black&White",
    "ADBE Brightness & Contrast 2",
    "ADBE Broadcast Colors",
    "ADBE CHANNEL MIXER",
    "ADBE Change Color",
    "ADBE Change To Color",
    "ADBE Color Balance (HLS)",
    "ADBE Color Balance 2",
    "ADBE CurvesCustom",
    "ADBE DigitalVideoLimiter",
    "ADBE Easy Levels2",
    "ADBE Exposure2",
    "ADBE Gamma/Pedestal/Gain2",
    "ADBE HUE SATURATION",
    "ADBE Leave Color",
    "ADBE Lumetri",
    "ADBE OCIO CDL Transform",
    "ADBE OCIO Color Space Transform",
    "ADBE OCIO Display Transform",
    "ADBE OCIO FILE Transform",
    "ADBE OCIO Look Transform",
    "ADBE PhotoFilterPS",
    "ADBE Pro Levels2",
    "ADBE SelectiveColor",
    "ADBE Tint",
    "ADBE Tritone",
    "ADBE Vibrance",
    "CC Color Offset",
    "CC Toner",
    // Distort: `cc::reach` has their bounds.
    "CC Bender",
    "CC Ripple Pulse",
    "CC Slant",
    "CC Smear",
    "CC Split",
    "CC Split 2",
    // Generate
    "ADBE 4ColorGradient",
    "ADBE Ramp",
    "CC Light Sweep",
    // Keying
    "ADBE Color Range",
    "ADBE Extract",
    "ADBE Spill2",
    "ADBE Unmult",
    // Matte
    "ADBE Simple Choker",
    // Noise & Grain
    "ADBE AIF Perlin Noise 3D",
    "ADBE Fractal Noise",
    "ADBE Noise HLS Auto2",
    "ADBE Noise HLS2",
    "ADBE Noise2",
    // Perspective
    "ADBE Bevel Alpha",
    "ADBE Bevel Edges",
    // Stylize
    "ADBE Cartoonify",
    "ADBE Color Emboss",
    "ADBE Emboss",
    "ADBE Find Edges",
    "ADBE Posterize",
    "ADBE Threshold2",
    "CC Burn Film",
    "CC Threshold",
    "CC Threshold RGB",
    "CS Vignette",
    // Transition
    "ADBE Block Dissolve",
    "ADBE IRIS_WIPE",
    "ADBE Linear Wipe",
    "ADBE Radial Wipe",
    "ADBE Venetian Blinds",
    "CC Grid Wipe",
    "CC Jaws",
    "CS LineSweep",
    // Utility
    "ADBE Apply Color LUT2",
    "ADBE Cineon Converter2",
    "ADBE Compander",
    "ADBE HDR ToneMap",
    "CC Overbrights",
];

/// A picture's extent while an effect moves it (render pixels, `f64`).
#[derive(Clone, Copy)]
pub(crate) struct Area {
    lo: DVec2,
    hi: DVec2,
}

impl Area {
    pub fn of(r: IRect) -> Self {
        Self {
            lo: DVec2::new(r.x0.into(), r.y0.into()),
            hi: DVec2::new(r.x1.into(), r.y1.into()),
        }
    }

    pub fn around(center: DVec2, radii: DVec2) -> Self {
        Self {
            lo: center - radii,
            hi: center + radii,
        }
    }

    pub fn corners(self) -> [DVec2; 4] {
        let Self { lo, hi } = self;
        [lo, DVec2::new(hi.x, lo.y), DVec2::new(lo.x, hi.y), hi]
    }

    fn bounds(points: impl IntoIterator<Item = DVec2>) -> Self {
        let none = Self {
            lo: DVec2::INFINITY,
            hi: DVec2::NEG_INFINITY,
        };
        points.into_iter().fold(none, |a, q| Self {
            lo: a.lo.min(q),
            hi: a.hi.max(q),
        })
    }

    /// The bounds after `map`, which keeps lines straight.
    pub fn mapped(self, map: impl Fn(DVec2) -> DVec2) -> Self {
        Self::bounds(self.corners().map(map))
    }

    pub fn grown(self, by: DVec2) -> Self {
        Self {
            lo: self.lo - by,
            hi: self.hi + by,
        }
    }

    /// Scaled about `center` by any amount between `by[0]` and `by[1]`.
    pub fn scaled(self, center: DVec2, by: [f64; 2]) -> Self {
        let corners = self.corners();
        Self::bounds(
            by.iter()
                .flat_map(|s| corners.map(|q| center + (q - center) * *s)),
        )
    }

    /// Turned about `center` by any angle from none to `angle` (radians).
    pub fn swept(self, center: DVec2, angle: f64) -> Self {
        use std::f64::consts::{FRAC_PI_2, TAU};
        let angle = angle.clamp(-TAU, TAU);
        let (from, to) = (angle.min(0.), angle.max(0.));
        Self::bounds(self.corners().into_iter().flat_map(|q| {
            let v = q - center;
            let start = v.to_angle();
            // The ends of the arc and where it crosses the axes.
            let axes = ((start + from) / FRAC_PI_2).ceil() as i32
                ..=((start + to) / FRAC_PI_2).floor() as i32;
            [from, to]
                .into_iter()
                .map(move |a| start + a)
                .chain(axes.map(|k| f64::from(k) * FRAC_PI_2))
                .map(move |a| center + DVec2::from_angle(a) * v.length())
        }))
    }

    pub fn union(self, other: Self) -> Self {
        Self::bounds([self.lo, self.hi, other.lo, other.hi])
    }

    /// With what `other` covers of `within`.
    pub fn joined(self, other: Self, within: Self) -> Self {
        let (lo, hi) = (other.lo.max(within.lo), other.hi.min(within.hi));
        if lo.cmplt(hi).all() {
            self.union(Self { lo, hi })
        } else {
            self
        }
    }

    /// The pixels it touches, with some room for the shaders' rounding.
    pub fn pixels(self) -> IRect {
        let whole = |v: f64| v.clamp(-f64::from(1 << 26), f64::from(1 << 26)) as i32;
        let (lo, hi) = ((self.lo - 0.05).floor(), (self.hi + 0.05).ceil());
        IRect::new(whole(lo.x), whole(lo.y), whole(hi.x), whole(hi.y))
    }
}

/// Whether transparent pixels stay so with the controls at `params`.
fn keeps_transparency(def: &EffectDef, params: &EffectParams<'_>) -> bool {
    let p = Params::new(def, params);
    match def.match_name.as_str() {
        "ADBE Easy Levels2" => levels::at(&p)[4] == levels::DEFAULT,
        "ADBE Pro Levels2" => [32, 33, 34, 35, 36].map(|id| p.f(id)) == levels::DEFAULT,
        // The channel is Alpha.
        "ADBE Invert" => p.popup(1) != 16,
        "CC Threshold" => p.popup(2) != 4,
        // It draws the bump map.
        "CC Ripple Pulse" => !p.b(5),
        _ => true,
    }
}

/// Effects that change a pixel's colour whatever its alpha.
const PER_PIXEL: &[&str] = &[
    "ADBE Black&White",
    "ADBE CHANNEL MIXER",
    "ADBE Color Balance (HLS)",
    "ADBE Color Balance 2",
    "ADBE Exposure2",
    "ADBE Fill",
    "ADBE Gamma/Pedestal/Gain2",
    "ADBE HUE SATURATION",
    "ADBE PhotoFilterPS",
    "ADBE Tint",
    "ADBE Tritone",
    "ADBE Vibrance",
];

/// Transitions, keys and mattes that take away alpha only.
const ALPHA_ONLY: &[&str] = &[
    "ADBE Block Dissolve",
    "ADBE Color Key",
    "ADBE Extract",
    "ADBE Gradient Wipe",
    "ADBE IRIS_WIPE",
    "ADBE Linear Color Key2",
    "ADBE Linear Wipe",
    "ADBE Luma Key",
    "ADBE Radial Wipe",
    "ADBE Set Matte3",
    "ADBE Venetian Blinds",
    "CC Grid Wipe",
    "CC Jaws",
    "CS LineSweep",
];

/// What passes between two effects in 8 and 16 bpc ([`Range`]), for those that
/// After Effects 26.2.1 runs on the GPU (GPU acceleration on, as it is by
/// default). All others read and write whole numbers from black to white.
/// Measured with 218 effects: docs/effects/value-range.md.
const RANGES: &[(Range, &[&str])] = &[
    (
        Range {
            gpu: true,
            takes: true,
            gives: true,
        },
        &[
            "ADBE Box Blur2",
            "ADBE Cineon Converter2",
            "ADBE Drop Shadow",
            "ADBE Exposure2",
            "ADBE Fill",
            "ADBE GROW BOUNDS",
            "ADBE Linear Wipe",
            "ADBE Minimax",
            "ADBE Noise2",
            "ADBE OCIO Color Space Transform",
            "ADBE OCIO Display Transform",
            "ADBE OCIO FILE Transform",
            "ADBE OCIO Look Transform",
            "ADBE Posterize",
            "ADBE Ramp",
            "ADBE Roughen Edges",
            "ADBE Set Channels",
            "ADBE Set Matte3",
            "ADBE Shift Channels",
            "ADBE Tritone",
            "ADBE Venetian Blinds",
            "Mettle SkyBox Blur",
            "Mettle SkyBox Chromatic Aberrat",
            "Mettle SkyBox Color Gradients",
            "Mettle SkyBox Converter",
            "Mettle SkyBox Denoise",
            "Mettle SkyBox Digital Glitch",
            "Mettle SkyBox Fractal Noise",
            "Mettle SkyBox Glow",
            "Mettle SkyBox Project 2D",
            "Mettle SkyBox Rotate Sphere",
            "Mettle SkyBox Sharpen",
            "Mettle SkyBox Viewer",
        ],
    ),
    // Their result is cut off.
    (
        Range {
            gpu: true,
            takes: true,
            gives: false,
        },
        &[
            "ADBE Brightness & Contrast 2",
            "ADBE Easy Levels2",
            "ADBE Fractal Noise",
            "ADBE Gaussian Blur 2",
            "ADBE HUE SATURATION",
            "ADBE Invert",
            "ADBE Lumetri",
            "ADBE Motion Blur",
            "ADBE Pro Levels2",
            "ADBE Sharpen",
        ],
    ),
    // So is what they read, but nothing is rounded.
    (
        Range {
            gpu: true,
            takes: false,
            gives: false,
        },
        &[
            "ADBE Change Color",
            "ADBE Channel Combiner",
            "ADBE Color Balance (HLS)",
            "ADBE DigitalVideoLimiter",
            "ADBE Find Edges",
            "ADBE Geometry2",
            "ADBE Glo2",
            "ADBE Offset",
        ],
    ),
];

fn range(name: &str) -> Range {
    let of = RANGES.iter().find(|(_, names)| names.contains(&name));
    of.map(|(range, _)| *range).unwrap_or_default()
}

/// Those whose controls tell what they do to alpha and colours.
const BY_CONTROLS: &[&str] = &[
    "ADBE AutoColor",
    "ADBE AutoContrast",
    "ADBE AutoLevels",
    "ADBE Dust & Scratches",
    "ADBE Easy Levels2",
    "ADBE Invert",
    "ADBE Matte Choker",
    "ADBE Median",
    "ADBE Minimax",
    "ADBE PS Arbitrary Map",
    "ADBE PS Median",
    "ADBE ShadowHighlight",
    "ADBE Shift Channels",
    "ADBE Simple Choker",
    "CC Threshold",
];

/// Effects that go by the colours all around or of the whole picture, those under
/// transparent pixels included, and leave these transparent: in AE 26.2.1 they make of a
/// masked picture what they make of the whole one, where the mask leaves it. (Not Equalize:
/// that counts what is visible.)
const COUNT_HIDDEN: &[&str] = &[
    "ADBE AutoColor",
    "ADBE AutoContrast",
    "ADBE AutoLevels",
    "ADBE Dust & Scratches",
    "ADBE Median",
    "ADBE PS Median",
    "ADBE ShadowHighlight",
];

/// What After Effects does to the colours under transparent pixels (26.2.1),
/// for an effect of [`BY_CONTROLS`].
fn transparency(def: &EffectDef, params: &EffectParams<'_>) -> Transparency {
    let name = def.match_name.as_str();
    let p = Params::new(def, params);
    if COUNT_HIDDEN.contains(&name) {
        // (Nothing is done: a radius of 0, all of the original.)
        let idle = match name {
            "ADBE Dust & Scratches" | "ADBE Median" | "ADBE PS Median" => p.f(1) <= 0.0,
            "ADBE ShadowHighlight" => p.f(16) >= 100.0,
            _ => false,
        };
        return Transparency {
            colors: Colors::PerPixel,
            reveals: (!idle).then(crate::kept_colors::put_back),
        };
    }
    // Whether the colours, and whether the alpha, are left alone.
    let (same_colors, same_alpha) = match name {
        "ADBE Invert" => (p.popup(1) == 16, p.popup(1) != 16),
        "ADBE Easy Levels2" => {
            let c = levels::at(&p);
            (
                c[..4].iter().all(|c| *c == levels::DEFAULT),
                c[4] == levels::DEFAULT,
            )
        }
        // Spreading shows what is there; the matte view, nothing of it.
        "ADBE Matte Choker" => (true, false),
        "ADBE Simple Choker" if p.popup(1) == 1 => (true, p.f(2) >= 0.0),
        // Of the alpha: opaque, with the colours that are there, where it passes.
        "CC Threshold" if p.popup(2) == 4 => (true, false),
        // The operations that end with more alpha than they began with.
        "ADBE Minimax" if matches!(p.popup(3), 2 | 6) => {
            (p.popup(3) == 6, !matches!(p.popup(1), 2 | 4))
        }
        "ADBE PS Arbitrary Map" => arbitrary_map::keeps(&p),
        // Red, Green, Blue and Alpha From.
        "ADBE Shift Channels" => {
            let from = [2, 3, 4, 1].map(|id| p.popup(id));
            (from[..3] == [2, 3, 4], from[3] == 1)
        }
        _ => return Transparency::default(),
    };
    Transparency {
        colors: match (same_colors, same_alpha) {
            (true, _) => Colors::Kept,
            (false, true) => Colors::PerPixel,
            _ => Colors::Lost,
        },
        reveals: (!same_alpha).then(crate::kept_colors::put_back),
    }
}

/// Effects that do not draw a part of their picture exactly as that part of the whole:
/// they go through half-size copies, add up along rows, scatter things, or need what only a
/// frame has (`tests/ink.rs` has the others draw both and compares every bit).
const NOT_IN_PARTS: &[&str] = &[
    "ADBE Basic Text2",
    "ADBE Bilateral",
    "ADBE Block Dissolve",
    "ADBE Box Blur",
    "ADBE Box Blur2",
    "ADBE Drop Shadow",
    "ADBE Echo",
    "ADBE Fast Blur",
    "ADBE Geometry2",
    "ADBE IRIS_WIPE",
    "ADBE KeyCleaner",
    "ADBE Linear Wipe",
    "ADBE Matte Choker",
    "ADBE Motion Blur",
    "ADBE OFMotionBlur",
    "ADBE PSL Drop Shadow",
    "ADBE PSL Inner Shadow",
    "ADBE Path Text",
    "ADBE Playgnd",
    "ADBE ProfileToProfile",
    "ADBE RESHAPE",
    "ADBE Radial Wipe",
    "ADBE RefineMatte",
    "ADBE RefineMatte2",
    "ADBE RefineRBMatte",
    "ADBE SCHMEAR",
    "ADBE Smart Blur",
    "ADBE Three-Way Color Corrector",
    "ADBE Tile",
    "ADBE Time Displacement",
    "ADBE Timewarp",
    "ADBE Venetian Blinds",
    "APC Foam",
    "APC Radio Waves",
    "APC Shatter",
    "APC Wave World",
    "CC Ball Action",
    "CC Bubbles",
    "CC Drizzle",
    "CC Glass",
    "CC Glue Gun",
    "CC Grid Wipe",
    "CC Hair",
    "CC Light Burst 2.5",
    "CC Mr. Mercury",
    "CC Overbrights",
    "CC PS Classic",
    "CC PS LE Classic",
    "CC Particle Systems II",
    "CC Particle World",
    "CC Radial Blur",
    "CC Rain",
    "CC Ripple Pulse",
    "CC Simple Wire Removal",
    "CC Snow",
    "CC Star Burst",
    "CC Vector Blur",
    "CC WarpoMatic",
    "CS CrossBlur",
    "CS LineSweep",
    "CSRainfall",
    "CSSnowfall",
    "Keylight 906",
    "Mettle SkyBox Blur",
    "Mettle SkyBox Glow",
    "VISINF Grain Implant",
    "VISINF Grain Removal",
];

/// Effects that blur, move and mix: what differs by a hair before them differs by no more
/// after ([`Effect::is_gentle`]). Not what draws a line somewhere (thresholds, keys,
/// contours), makes differences greater (levels, exposure, glows, sharpening), measures the
/// picture or moves pixels by another's values.
const GENTLE: &[&str] = &[
    "ADBE Box Blur2",
    "ADBE Channel Blur",
    "ADBE Corner Pin",
    "ADBE Drop Shadow",
    "ADBE Fill",
    "ADBE Gaussian Blur 2",
    "ADBE Geometry2",
    "ADBE Invert",
    "ADBE Mirror",
    "ADBE Motion Blur",
    "ADBE Noise2",
    "ADBE Offset",
    "ADBE PhotoFilterPS",
    "ADBE Radial Blur",
    "ADBE Ramp",
    "ADBE Tint",
    "CC Composite",
];

/// Effects that change colours by curves without jumps, or add light: what differs by a
/// hair before them may differ by some more after ([`Effect::is_smooth`]).
const SMOOTH: &[&str] = &[
    "ADBE Black&White",
    "ADBE Brightness & Contrast 2",
    "ADBE CHANNEL MIXER",
    "ADBE Color Balance (HLS)",
    "ADBE Color Balance 2",
    "ADBE CurvesCustom",
    "ADBE Easy Levels2",
    "ADBE Exposure2",
    "ADBE Glo2",
    "ADBE HUE SATURATION",
    "ADBE Lumetri",
    "ADBE Pro Levels2",
    "ADBE Sharpen",
    "ADBE Tritone",
    "ADBE Unsharp Mask2",
    "ADBE Vibrance",
    "CC Toner",
];

/// Of [`NOT_IN_PARTS`] those whose parts are rounded otherwise and nothing else: they add up
/// along rows. Measured at 1500 × 1000 behind a matte and of a comp with little in it, with
/// settings of all kinds.
const NEARLY: &[&str] = &[
    "ADBE Box Blur",
    "ADBE Box Blur2",
    "ADBE Drop Shadow",
    "ADBE Fast Blur",
    "ADBE Linear Wipe",
    "ADBE Matte Choker",
    "ADBE Motion Blur",
    "ADBE Radial Wipe",
    "ADBE Venetian Blinds",
];

/// Effects that draw beyond the box of a layer's masks
/// ([`Effect::draws_beyond_masks`]): in AE 26.2.1 each made the same picture of a masked
/// layer as of a comp with that layer in it, those that show another layer (Blend, Set
/// Channels, …) when they are set to one. (Others need not: CC Kaleida, CC HexTile, CC
/// Light Rays, CC Griddler, CC Star Burst and Fractal stay within it, as they do here.)
const BEYOND_MASKS: &[&str] = &[
    "ADBE AutoColor",
    "ADBE AutoContrast",
    "ADBE AutoLevels",
    "ADBE Basic 3D",
    "ADBE Blend",
    "ADBE Brush Strokes",
    "ADBE Bulge",
    "ADBE Camera Lens Blur",
    "ADBE Checkerboard",
    "ADBE Circle",
    "ADBE Color Link",
    "ADBE Compound Blur",
    "ADBE Dust & Scratches",
    "ADBE Eyedropper Fill",
    "ADBE Grid",
    "ADBE KeyCleaner",
    "ADBE Lightning",
    "ADBE Lightning 2",
    "ADBE Magnify",
    "ADBE Median",
    "ADBE Mirror",
    "ADBE Mosaic",
    "ADBE Offset",
    "ADBE Optics Compensation",
    "ADBE PS Median",
    "ADBE Polar Coordinates",
    "ADBE Radial Blur",
    "ADBE Radial Shadow",
    "ADBE Scatter",
    "ADBE Set Channels",
    "ADBE ShadowHighlight",
    "ADBE Solid Composite",
    "ADBE Turbulent Displace",
    "ADBE Twirl",
    "ADBE Wave Warp",
    "APC CardWipeCam",
    "APC Caustics",
    "CC Bend It",
    "CC Blobbylize",
    "CC Cylinder",
    "CC Glass",
    "CC Glass Wipe",
    "CC Hair",
    "CC Light Burst 2.5",
    "CC Mr. Smoothie",
    "CC PS Classic",
    "CC PS LE Classic",
    "CC Particle World",
    "CC Plastic",
    "CC Power Pin",
    "CC Radial Fast Blur",
    "CC Radial ScaleWipe",
    "CC Rain",
    "CC Scatterize",
    "CC Snow",
    "CC Split",
    "CC Split 2",
    "CC Vector Blur",
    "CC WarpoMatic",
];

/// Effects whose bump map is made of the colours of a layer, its transparent pixels'
/// included ([`Effect::sees_colors_under`]). They are in [`BEYOND_MASKS`].
const SEE_COLORS: &[&str] = &["CC Blobbylize", "CC Glass", "CC Hair", "CC Plastic"];

/// `effect` with what the lists above say of it, where they do. `draws_for`: the
/// one of AE's obsolete effects it draws for, none of which runs on the GPU.
pub(crate) fn told(effect: Arc<dyn Effect>, draws_for: Option<&str>) -> Arc<dyn Effect> {
    let name = effect.def().match_name.as_str();
    let obsolete = draws_for.is_some();
    let ink = FROM_INK.contains(&name);
    let colors = match name {
        _ if ALPHA_ONLY.contains(&name) => Some(Colors::Kept),
        _ if PER_PIXEL.contains(&name) => Some(Colors::PerPixel),
        _ if BY_CONTROLS.contains(&name) => None,
        _ => Some(Colors::Lost),
    };
    let range = if obsolete {
        Range::default()
    } else {
        range(name)
    };
    let hairs = match name {
        _ if GENTLE.contains(&name) => Hairs::Kept,
        _ if SMOOTH.contains(&name) => Hairs::Grow,
        _ => Hairs::Split,
    };
    let parts = match name {
        _ if obsolete => Parts::Others,
        _ if NEARLY.contains(&name) => Parts::Near,
        _ if NOT_IN_PARTS.contains(&name) => Parts::Others,
        _ => Parts::Same,
    };
    let beyond = BEYOND_MASKS.contains(&draws_for.unwrap_or(name));
    if !ink
        && parts == Parts::Others
        && hairs == Hairs::Split
        && !beyond
        && range == Range::default()
        && colors == Some(Colors::Lost)
    {
        return effect;
    }
    Arc::new(Told {
        effect,
        ink,
        colors,
        range,
        parts,
        hairs,
        beyond,
    })
}

/// How a part of an effect's picture is to that part of the whole one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Parts {
    Same,
    Near,
    Others,
}

/// What becomes of a difference too small to see.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hairs {
    Kept,
    Grow,
    Split,
}

/// An effect and what the lists say of it.
struct Told {
    effect: Arc<dyn Effect>,
    /// One of [`FROM_INK`].
    ink: bool,
    /// What it does to the colours under transparent pixels (`None`: its controls tell).
    colors: Option<Colors>,
    range: Range,
    parts: Parts,
    hairs: Hairs,
    /// One of [`BEYOND_MASKS`].
    beyond: bool,
}

impl Told {
    /// Its shader has the frame's number, but asks for it only with "Randomize Every Frame".
    fn is_still(&self, params: &EffectParams<'_>) -> bool {
        self.def().match_name.as_str() == "ADBE Scatter" && !Params::new(self.def(), params).b(3)
    }
}

// (Clippy says which method of the trait is missing here; see the test below.)
#[deny(clippy::missing_trait_methods)]
impl Effect for Told {
    fn range(&self) -> Range {
        self.range
    }

    fn same_in_parts(&self) -> bool {
        self.parts == Parts::Same
    }

    fn near_in_parts(&self) -> bool {
        self.parts == Parts::Near
    }

    fn is_gentle(&self) -> bool {
        self.hairs == Hairs::Kept
    }

    fn is_smooth(&self) -> bool {
        self.hairs != Hairs::Split
    }

    fn draws_beyond_masks(&self) -> bool {
        self.beyond
    }

    fn is_transition(&self) -> bool {
        self.effect.is_transition()
    }

    fn takes_hidden_colors(&self) -> bool {
        self.effect.takes_hidden_colors()
    }

    fn sees_colors_under(&self) -> Option<Arc<dyn Effect>> {
        let name = self.effect.def().match_name.as_str();
        let own = self.effect.sees_colors_under();
        own.or_else(|| {
            SEE_COLORS
                .contains(&name)
                .then(crate::kept_colors::put_back)
        })
    }

    fn ink_output(&self, params: &EffectParams<'_>, ink: IRect) -> Option<IRect> {
        if !self.ink {
            return self.effect.ink_output(params, ink);
        }
        keeps_transparency(self.effect.def(), params).then(|| {
            distort::cc::reach(Params::new(self.effect.def(), params), ink)
                .unwrap_or_else(|| self.effect.output_bounds(params, ink))
        })
    }

    fn ink_in_room(&self, params: &EffectParams<'_>, ink: IRect, all: IRect) -> Option<IRect> {
        self.effect.ink_in_room(params, ink, all)
    }

    fn draws_within(&self, params: &EffectParams<'_>, ink: IRect) -> Option<IRect> {
        let name = self.effect.def().match_name.as_str();
        if !COUNT_HIDDEN.contains(&name) {
            return self.effect.draws_within(params, ink);
        }
        // The medians, where they are of the alpha too: near the layer's edges, where the
        // window has less of what is transparent.
        let p = Params::new(self.effect.def(), params);
        let of_alpha = match name {
            "ADBE Dust & Scratches" => p.b(3),
            "ADBE Median" | "ADBE PS Median" => p.b(2),
            _ => false,
        };
        let reach = (p.f(1) * params.scale).ceil() as i32;
        Some(match of_alpha && !ink.is_empty() {
            true => ink.inflate(reach),
            false => ink,
        })
    }

    fn transparency(&self, params: &EffectParams<'_>) -> Transparency {
        match self.colors {
            Some(colors) => colors.into(),
            None => transparency(self.effect.def(), params),
        }
    }

    fn filters_transformed_vectors(&self, instance: &RenderEffect) -> bool {
        self.effect.filters_transformed_vectors(instance)
    }

    fn repeats_edges(&self, instance: &RenderEffect) -> bool {
        self.effect.repeats_edges(instance)
    }

    fn sees_only_what_it_draws(&self, instance: &RenderEffect) -> bool {
        self.effect.sees_only_what_it_draws(instance)
    }

    fn scene_lights(&self, p: &EffectParams<'_>) -> bool {
        self.effect.scene_lights(p)
    }

    fn scene_times(&self, p: &EffectParams<'_>) -> Vec<Time> {
        self.effect.scene_times(p)
    }

    fn def(&self) -> &EffectDef {
        self.effect.def()
    }

    fn renders_pixels(&self) -> bool {
        self.effect.renders_pixels()
    }

    fn resolve_alias(&self, instance: &RenderEffect) -> Option<(Arc<dyn Effect>, RenderEffect)> {
        self.effect.resolve_alias(instance)
    }

    fn resolve_alias_by_keys(
        &self,
        instance: &RenderEffect,
        keys: &mut dyn FnMut(&[u32]) -> Vec<bae_render::effect::ParameterKeys>,
    ) -> Option<(Arc<dyn Effect>, RenderEffect)> {
        self.effect.resolve_alias_by_keys(instance, keys)
    }

    fn stand_in(&self, plugin: &EffectDef) -> Option<Arc<dyn Effect>> {
        self.effect.stand_in(plugin)
    }

    fn listens(&self) -> bool {
        self.effect.listens()
    }

    fn gets_only_ink(&self) -> bool {
        self.effect.gets_only_ink()
    }

    fn beyond_seen(&self) -> f64 {
        self.effect.beyond_seen()
    }

    fn variant(&self) -> u64 {
        self.effect.variant()
    }

    fn output_bounds(&self, params: &EffectParams<'_>, input: IRect) -> IRect {
        self.effect.output_bounds(params, input)
    }

    fn input_roi(&self, params: &EffectParams<'_>, output_roi: IRect) -> IRect {
        self.effect.input_roi(params, output_roi)
    }

    fn required_input(&self, params: &EffectParams<'_>, output: IRect, available: IRect) -> IRect {
        self.effect.required_input(params, output, available)
    }

    fn uses_scene(&self, p: &EffectParams<'_>) -> bool {
        self.effect.uses_scene(p)
    }

    fn uses_comp_layers(&self) -> bool {
        self.effect.uses_comp_layers()
    }

    fn layer_detail(&self) -> bae_render::effect::LayerDetail {
        self.effect.layer_detail()
    }

    fn parameter_times(&self, p: &EffectParams<'_>) -> Vec<Time> {
        self.effect.parameter_times(p)
    }

    fn parameter_keys(&self) -> bool {
        self.effect.parameter_keys()
    }
    fn parameter_ids(&self) -> &'static [u32] {
        self.effect.parameter_ids()
    }
    fn integrated_parameters(&self) -> &'static [u32] {
        self.effect.integrated_parameters()
    }

    fn full_surface(&self) -> bool {
        self.effect.full_surface()
    }

    fn varies_with_time(&self, params: &EffectParams<'_>) -> bool {
        !self.is_still(params) && self.effect.varies_with_time(params)
    }

    fn kept_by(&self, params: &EffectParams<'_>) -> (bool, u64) {
        let (varies, own) = self.effect.kept_by(params);
        (varies && !self.is_still(params), own)
    }

    fn layer_dependencies(&self, params: &EffectParams<'_>) -> Vec<LayerDependency> {
        self.effect.layer_dependencies(params)
    }

    fn layers_at_once(&self, params: &EffectParams<'_>) -> Option<usize> {
        self.effect.layers_at_once(params)
    }

    fn accepts_aligned_layer_roi(&self) -> bool {
        self.effect.accepts_aligned_layer_roi()
    }

    fn mask_dependencies(&self, params: &EffectParams<'_>) -> Vec<MaskSelect> {
        self.effect.mask_dependencies(params)
    }

    fn path_dependencies(&self, params: &EffectParams<'_>) -> Option<MaskSelect> {
        self.effect.path_dependencies(params)
    }

    fn keeps_opaque(&self, instance: &RenderEffect) -> bool {
        self.effect.keeps_opaque(instance)
    }

    fn premultiplies_input(&self, params: &EffectParams<'_>, input: &GpuImage) -> bool {
        self.effect.premultiplies_input(params, input)
    }

    fn parameter_sample_times(&self, params: &EffectParams<'_>) -> Vec<Time> {
        self.effect.parameter_sample_times(params)
    }

    fn prepare(&self) {
        self.effect.prepare();
    }

    fn may_wait(&self) -> bool {
        self.effect.may_wait()
    }

    fn traces_inputs(&self) -> bool {
        self.effect.traces_inputs()
    }

    fn starts_ahead(&self, params: &EffectParams<'_>) -> Vec<(Time, LayerDependency)> {
        self.effect.starts_ahead(params)
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let out = self.effect.render(ctx, params, input, output_roi)?;
        // Settings that change nothing hand the input on as it is.
        if out.texture == input.texture && !params.input.is(params.store()) {
            return crate::common::stored(ctx, &out, params.store());
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    /// The methods between `from` and the end of that block of a source file.
    fn methods(source: &str, from: &str) -> BTreeSet<String> {
        let block = source.lines().skip_while(|l| !l.starts_with(from));
        let block = block.take_while(|l| *l != "}");
        let names = block.filter_map(|l| l.strip_prefix("    fn "));
        let end = |l: &str| l.find(['(', '<']).unwrap();
        names.map(|l| l[..end(l)].to_owned()).collect()
    }

    /// A method of [`super::Effect`] that `Told` leaves out answers with the trait's default,
    /// whatever the effect inside says, and nothing tells: CC Particle World no longer drew
    /// in its plug-in's place that way.
    #[test]
    fn what_wraps_an_effect_passes_every_method_on() {
        let all = methods(
            include_str!("../../bae-render/src/effect.rs"),
            "pub trait Effect:",
        );
        assert!(all.len() > 30 && all.contains("render"), "{all:?}");
        let told = methods(include_str!("ink.rs"), "impl Effect for Told");
        let left_out: Vec<_> = all.difference(&told).collect();
        assert!(left_out.is_empty(), "not passed on: {left_out:?}");
    }
}
