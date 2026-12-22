//! Paints: fill and stroke settings, colours and gradients (AE-SHP-016..028).
//!
//! Colours are straight (unpremultiplied) RGBA in the project working space,
//! clamped to `[0, 1]` like AE does for shape paints (AE-SHP-016).

use std::hash::{Hash, Hasher};

use bae_model::gradient::GradientColors;
use kurbo::{Affine, Point, Vec2};

use crate::variable_stroke::WidthProfile;

/// Straight RGBA, each channel in `[0, 1]`.
pub type Rgba = [f32; 4];

/// Clamps a project colour (`[f64; 4]`, may exceed 0–1 in 32-bit projects) to a
/// shape paint colour.
pub fn paint_color(c: [f64; 4]) -> Rgba {
    c.map(|v| {
        if v.is_nan() {
            0.0
        } else {
            v.clamp(0.0, 1.0) as f32
        }
    })
}

/// Non-zero or even-odd (AE-SHP-017).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FillRule {
    #[default]
    NonZero,
    EvenOdd,
}

impl FillRule {
    /// From the project token (`non_zero` / `even_odd`).
    pub fn from_token(token: &str) -> Self {
        match token {
            "even_odd" => FillRule::EvenOdd,
            _ => FillRule::NonZero,
        }
    }
}

/// Line cap (AE-SHP-019).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LineCap {
    #[default]
    Butt,
    Round,
    /// Square cap extending half the width beyond the end.
    Projecting,
}

impl LineCap {
    /// From the project token (`butt` / `round` / `projecting`).
    pub fn from_token(token: &str) -> Self {
        match token {
            "round" => LineCap::Round,
            "projecting" => LineCap::Projecting,
            _ => LineCap::Butt,
        }
    }
}

/// Line join (AE-SHP-019).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LineJoin {
    #[default]
    Miter,
    Round,
    Bevel,
}

impl LineJoin {
    /// From the project token (`miter` / `round` / `bevel`).
    pub fn from_token(token: &str) -> Self {
        match token {
            "round" => LineJoin::Round,
            "bevel" => LineJoin::Bevel,
            _ => LineJoin::Miter,
        }
    }
}

/// Stroke geometry settings (AE-SHP-018..020). Width and dashes are in the
/// stroke's group space; enclosing transforms scale them.
#[derive(Clone, Debug, PartialEq)]
pub struct StrokeStyle {
    pub width: f64,
    pub cap: LineCap,
    pub join: LineJoin,
    /// Miter length / width ratio above which a miter becomes a bevel.
    pub miter_limit: f64,
    /// Dash, gap, dash, gap … in pixels; empty = solid.
    pub dashes: Vec<f64>,
    /// Dash offset in pixels (SVG `stroke-dashoffset` semantics).
    pub dash_offset: f64,
    /// Taper and Wave (AE-SHP-021, AE-SHP-022).
    pub profile: WidthProfile,
}

impl Default for StrokeStyle {
    fn default() -> Self {
        Self {
            width: 2.0,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter_limit: 4.0,
            dashes: Vec::new(),
            dash_offset: 0.0,
            profile: WidthProfile::default(),
        }
    }
}

impl StrokeStyle {
    /// The dash pattern that is actually applied: empty when solid (no entries,
    /// a negative or non-finite entry, or all zero); odd patterns are repeated to
    /// make them even (SVG semantics, AE-SHP-020).
    pub fn effective_dashes(&self) -> Vec<f64> {
        let d = &self.dashes;
        if d.is_empty()
            || d.iter().any(|v| !v.is_finite() || *v < 0.0)
            || d.iter().all(|v| *v == 0.0)
        {
            return Vec::new();
        }
        if d.len() % 2 == 1 {
            d.iter().chain(d.iter()).copied().collect()
        } else {
            d.clone()
        }
    }

    /// The dash offset and pattern as strokers draw them: they drop a dash of
    /// no length, which AE draws as its caps (dots with Round Cap), so it
    /// gets a hundredth of a pixel of the gap after it, around where it is
    /// (a dot on the path's very end shows too).
    pub(crate) fn drawn_dashes(&self) -> (f64, Vec<f64>) {
        const DOT: f64 = 0.01;
        let mut dashes = self.effective_dashes();
        let mut offset = self.dash_offset;
        for pair in dashes.as_chunks_mut::<2>().0 {
            if pair[0] == 0.0 && pair[1] > DOT {
                *pair = [DOT, pair[1] - DOT];
                offset = self.dash_offset + DOT / 2.0;
            }
        }
        (offset, dashes)
    }

    /// Half the width of the stroke outline beyond the path in the worst case
    /// (miter joins and projecting caps), for bounds.
    pub fn outset(&self) -> f64 {
        let half = self.width.max(0.0) / 2.0;
        let join = match self.join {
            LineJoin::Miter => self.miter_limit.max(1.0),
            _ => 1.0,
        };
        let cap = match self.cap {
            LineCap::Projecting => std::f64::consts::SQRT_2,
            _ => 1.0,
        };
        half * join.max(cap)
    }

    /// How far AE's `sourceRectAtTime(t, true)` reaches beyond the path (AE
    /// 26.2.1): half the width, for miter joins once more for every unit of
    /// the miter limit; projecting caps √2 times that.
    pub fn ae_extent(&self) -> f64 {
        let half = self.width.max(0.0) / 2.0;
        let join = match self.join {
            LineJoin::Miter => half * (self.miter_limit.max(1.0) + 1.0),
            _ => half,
        };
        match self.cap {
            LineCap::Projecting => join * std::f64::consts::SQRT_2,
            _ => join,
        }
    }

    /// kurbo stroke settings (used for outline generation, hit testing and by the
    /// Vello encoder).
    pub fn to_kurbo(&self) -> kurbo::Stroke {
        let cap = match self.cap {
            LineCap::Butt => kurbo::Cap::Butt,
            LineCap::Round => kurbo::Cap::Round,
            LineCap::Projecting => kurbo::Cap::Square,
        };
        let join = match self.join {
            LineJoin::Miter => kurbo::Join::Miter,
            LineJoin::Round => kurbo::Join::Round,
            LineJoin::Bevel => kurbo::Join::Bevel,
        };
        let (dash_offset, dashes) = self.drawn_dashes();
        kurbo::Stroke::new(self.width.max(0.0))
            .with_caps(cap)
            .with_join(join)
            .with_miter_limit(self.miter_limit.max(1.0))
            .with_dashes(dash_offset, dashes)
    }
}

/// One stop of a combined colour + opacity ramp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientStop {
    /// Position in `[0, 1]`.
    pub offset: f32,
    pub color: Rgba,
}

/// Linear or radial (AE-SHP-027/028).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GradientKind {
    Linear,
    Radial {
        /// Percent, −100..100: moves the focal point towards the end point.
        highlight_length: f64,
        /// Degrees, relative to the start → end direction, clockwise.
        highlight_angle: f64,
    },
}

/// A gradient in the paint's group space.
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    pub kind: GradientKind,
    pub start: Point,
    pub end: Point,
    /// Sorted by offset; colours beyond the ends extend (pad).
    pub stops: Vec<GradientStop>,
    /// Its Scale and Rotation (AE 26, AE-SHP-063): the whole gradient,
    /// points included, about the group's origin.
    pub transform: Affine,
}

impl Gradient {
    /// A linear gradient's ends with its Scale and Rotation. The lines of one
    /// colour turn with an uneven Scale, so the end is where the last of them
    /// is nearest to the start, not where the End Point itself goes.
    pub fn linear_ends(&self) -> (Point, Point) {
        let start = self.transform * self.start;
        let along = self.end - self.start;
        let [a, b, c, d, ..] = self.transform.as_coeffs();
        let det = a * d - b * c;
        // How fast the gradient runs, as a vector across its lines.
        let speed =
            Vec2::new(d * along.x - b * along.y, a * along.y - c * along.x) / det / along.hypot2();
        if !speed.is_finite() || speed.hypot2() == 0.0 {
            return (start, self.transform * self.end);
        }
        (start, start + speed / speed.hypot2())
    }

    /// Combines AE's flat gradient data — `[pos, r, g, b]` × `color_stops`, then
    /// `[pos, alpha]` per opacity stop (AE-SHP-025, the `colors` attribute) — into
    /// one ramp with a stop at every colour and opacity stop position. Without
    /// data the ramp is white → black.
    pub fn stops_from_ae(colors: &[f64], color_stops: usize) -> Vec<GradientStop> {
        Self::stops_from_colors(&GradientColors::parse(colors, color_stops, 0))
    }

    /// The ramp of a gradient's colors: a stop at every colour and opacity
    /// stop, and along the blend curve where a midpoint is not half way.
    pub fn stops_from_colors(g: &GradientColors) -> Vec<GradientStop> {
        g.ramp_positions(MIDPOINT_SAMPLES)
            .into_iter()
            .map(|t| {
                let rgb = g.color_at(t);
                GradientStop {
                    offset: t as f32,
                    color: paint_color([rgb[0], rgb[1], rgb[2], g.alpha_at(t)]),
                }
            })
            .collect()
    }
}

/// Stops on the blend curve in a gap whose midpoint is not half way (the
/// ramp is straight between stops).
const MIDPOINT_SAMPLES: usize = 15;

/// What a paint draws with.
#[derive(Clone, Debug, PartialEq)]
pub enum Brush {
    Solid(Rgba),
    Gradient(Gradient),
}

/// Blend modes available to shape groups and paints (AE-SHP-005): the Lottie
/// subset Vello draws, and AE's other modes of the shape menu, which need
/// passes of their own ([`BlendMode::needs_passes`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
    LinearBurn,
    DarkerColor,
    Add,
    LighterColor,
    LinearLight,
    VividLight,
    PinLight,
    HardMix,
}

impl BlendMode {
    /// A mode Vello does not have: the item is rendered on its own and blended
    /// with what is below it in a pass of its own (GPU only; the CPU fallback
    /// draws it Normal).
    pub fn needs_passes(self) -> bool {
        matches!(
            self,
            BlendMode::LinearBurn
                | BlendMode::DarkerColor
                | BlendMode::Add
                | BlendMode::LighterColor
                | BlendMode::LinearLight
                | BlendMode::VividLight
                | BlendMode::PinLight
                | BlendMode::HardMix
        )
    }

    /// From a project blend-mode token (`bae_model::schema::BLEND_MODES`).
    /// `None` for modes shapes cannot draw yet.
    pub fn from_token(token: &str) -> Option<Self> {
        Some(match token {
            "normal" => BlendMode::Normal,
            "multiply" => BlendMode::Multiply,
            "screen" => BlendMode::Screen,
            "overlay" => BlendMode::Overlay,
            "darken" => BlendMode::Darken,
            "lighten" => BlendMode::Lighten,
            "color_dodge" => BlendMode::ColorDodge,
            "color_burn" => BlendMode::ColorBurn,
            "hard_light" => BlendMode::HardLight,
            "soft_light" => BlendMode::SoftLight,
            "difference" => BlendMode::Difference,
            "exclusion" => BlendMode::Exclusion,
            "hue" => BlendMode::Hue,
            "saturation" => BlendMode::Saturation,
            "color" => BlendMode::Color,
            "luminosity" => BlendMode::Luminosity,
            "linear_burn" => BlendMode::LinearBurn,
            "darker_color" => BlendMode::DarkerColor,
            "add" | "linear_dodge" => BlendMode::Add,
            "lighter_color" => BlendMode::LighterColor,
            "linear_light" => BlendMode::LinearLight,
            "vivid_light" => BlendMode::VividLight,
            "pin_light" => BlendMode::PinLight,
            "hard_mix" => BlendMode::HardMix,
            _ => return None,
        })
    }
}

/// Where a paint goes relative to the paint above it (AE-SHP-004).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Composite {
    /// Below previous in same group (default).
    #[default]
    Below,
    /// Above previous in same group.
    Above,
}

impl Composite {
    /// From the project token (`below` / `above`).
    pub fn from_token(token: &str) -> Self {
        match token {
            "above" => Composite::Above,
            _ => Composite::Below,
        }
    }
}

/// Fill or stroke.
#[derive(Clone, Debug, PartialEq)]
pub enum PaintKind {
    Fill(FillRule),
    Stroke(StrokeStyle),
}

/// A paint item of a shape group: Fill, Stroke, Gradient Fill or Gradient Stroke.
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    pub kind: PaintKind,
    pub brush: Brush,
    /// `[0, 1]`.
    pub opacity: f64,
    pub blend: BlendMode,
    pub composite: Composite,
}

pub(crate) fn hash_f64(v: f64, h: &mut impl Hasher) {
    v.to_bits().hash(h);
}

impl Brush {
    pub(crate) fn hash_into(&self, h: &mut impl Hasher) {
        match self {
            Brush::Solid(c) => {
                0u8.hash(h);
                c.map(f32::to_bits).hash(h);
            }
            Brush::Gradient(g) => {
                1u8.hash(h);
                match g.kind {
                    GradientKind::Linear => 0u8.hash(h),
                    GradientKind::Radial {
                        highlight_length,
                        highlight_angle,
                    } => {
                        1u8.hash(h);
                        hash_f64(highlight_length, h);
                        hash_f64(highlight_angle, h);
                    }
                }
                for p in [g.start, g.end] {
                    hash_f64(p.x, h);
                    hash_f64(p.y, h);
                }
                for c in g.transform.as_coeffs() {
                    hash_f64(c, h);
                }
                for s in &g.stops {
                    s.offset.to_bits().hash(h);
                    s.color.map(f32::to_bits).hash(h);
                }
            }
        }
    }
}

impl StrokeStyle {
    pub(crate) fn hash_into(&self, h: &mut impl Hasher) {
        hash_f64(self.width, h);
        self.cap.hash(h);
        self.join.hash(h);
        hash_f64(self.miter_limit, h);
        self.dashes.len().hash(h);
        for d in &self.dashes {
            hash_f64(*d, h);
        }
        hash_f64(self.dash_offset, h);
        self.profile.hash_into(h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_clamp_to_unit_range() {
        assert_eq!(
            paint_color([1.5, -0.2, 0.5, f64::NAN]),
            [1.0, 0.0, 0.5, 0.0]
        );
    }

    #[test]
    fn dash_patterns() {
        let mut s = StrokeStyle {
            dashes: vec![10.0],
            ..StrokeStyle::default()
        };
        assert_eq!(s.effective_dashes(), vec![10.0, 10.0]);
        s.dashes = vec![0.0, 0.0];
        assert!(s.effective_dashes().is_empty());
        s.dashes = vec![5.0, -1.0];
        assert!(s.effective_dashes().is_empty());
        s.dashes = vec![0.0, 4.0];
        assert_eq!(s.effective_dashes(), vec![0.0, 4.0]);
        // A dash of no length still shows its caps.
        let drawn = s.to_kurbo();
        assert_eq!(drawn.dash_pattern.as_slice(), [0.01, 3.99]);
        assert_eq!(drawn.dash_offset, 0.005);
    }

    #[test]
    fn stroke_outset_covers_miters_and_caps() {
        let s = StrokeStyle {
            width: 10.0,
            ..StrokeStyle::default()
        };
        assert_eq!(s.outset(), 20.0);
        let round = StrokeStyle {
            join: LineJoin::Round,
            ..s.clone()
        };
        assert_eq!(round.outset(), 5.0);
    }

    #[test]
    fn gradient_ramp_merges_colour_and_opacity_stops() {
        // Two colour stops (red → blue) and opacity 1 → 0 at 0 and 0.5.
        let data = [
            0.0, 1.0, 0.0, 0.0, //
            1.0, 0.0, 0.0, 1.0, //
            0.0, 1.0, //
            0.5, 0.0,
        ];
        let stops = Gradient::stops_from_ae(&data, 2);
        assert_eq!(stops.len(), 3);
        assert_eq!(stops[0].color, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(stops[1].offset, 0.5);
        assert_eq!(stops[1].color, [0.5, 0.0, 0.5, 0.0]);
        assert_eq!(stops[2].color, [0.0, 0.0, 1.0, 0.0]);
        // No data: white → black.
        assert_eq!(Gradient::stops_from_ae(&[], 2).len(), 2);
    }

    #[test]
    fn tokens() {
        assert_eq!(BlendMode::from_token("screen"), Some(BlendMode::Screen));
        assert_eq!(BlendMode::from_token("dissolve"), None);
        assert_eq!(LineCap::from_token("projecting"), LineCap::Projecting);
        assert_eq!(LineJoin::from_token("bevel"), LineJoin::Bevel);
        assert_eq!(FillRule::from_token("even_odd"), FillRule::EvenOdd);
        assert_eq!(Composite::from_token("above"), Composite::Above);
    }

    /// AE 26.2.1's greys (255 at the start) of a white to black gradient from
    /// 120, 90 to 200, 110 with a Scale of 50, 200 %.
    #[test]
    fn an_uneven_scale_slants_a_linear_gradient() {
        let g = Gradient {
            kind: GradientKind::Linear,
            start: Point::new(120.0, 90.0),
            end: Point::new(200.0, 110.0),
            stops: Vec::new(),
            transform: Affine::scale_non_uniform(0.5, 2.0),
        };
        let (start, end) = g.linear_ends();
        for (x, grey) in [(80.0, 165.0), (100.0, 45.0)] {
            let t = (Point::new(x, 100.0) - start).dot(end - start) / (end - start).hypot2();
            assert!((255.0 * (1.0 - t) - grey).abs() < 1.0, "{x}: {t}");
        }
        let plain = Gradient {
            transform: Affine::IDENTITY,
            ..g
        };
        let (start, end) = plain.linear_ends();
        assert!((start - plain.start).hypot() < 1e-9 && (end - plain.end).hypot() < 1e-9);
    }
}
