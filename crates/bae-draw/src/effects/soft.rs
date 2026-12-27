//! Effects that are pictures: shadows, glows, feather and blur. Whoever draws makes the picture
//! ([`Sources::soft`](crate::scene::Sources::soft)); here is what of, and where it goes. Widths are
//! as measured in Illustrator 30.4: a shadow of 5 points is a Gaussian blur of 5.

use bae_vector::BlendMode;
use bae_vector::kurbo::{Affine, Rect};
use bae_vector::scene::{DrawItem, LayerDraw};

use super::{FEATHER, GAUSSIAN_BLUR, INNER_GLOW, OUTER_GLOW, SHADOW, Set};

/// Illustrator's numbers of blending modes.
pub const BLENDS: [BlendMode; 16] = [
    BlendMode::Normal,
    BlendMode::Multiply,
    BlendMode::Screen,
    BlendMode::Overlay,
    BlendMode::SoftLight,
    BlendMode::HardLight,
    BlendMode::ColorDodge,
    BlendMode::ColorBurn,
    BlendMode::Darken,
    BlendMode::Lighten,
    BlendMode::Difference,
    BlendMode::Exclusion,
    BlendMode::Hue,
    BlendMode::Saturation,
    BlendMode::Color,
    BlendMode::Luminosity,
];

/// What is made of a picture of something. Lengths are points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Soft {
    /// All of it in one color, and blurred.
    Cast { blur: f64, color: [f64; 3] },
    /// All of it in its own colors, blurred, and `by` of 1 taken from red, green and blue.
    Dark { blur: f64, by: f64 },
    /// One color inside it, the less the further from its edge; `middle`: the more.
    Inner {
        blur: f64,
        color: [f64; 3],
        middle: bool,
    },
    /// It, the less the nearer to its edge.
    Feather { radius: f64 },
    /// It, blurred.
    Blur { blur: f64 },
}

impl Soft {
    /// How far it goes beyond what it is of.
    pub fn reach(&self) -> f64 {
        match self {
            Soft::Cast { blur, .. } | Soft::Dark { blur, .. } | Soft::Blur { blur } => blur * 3.0,
            // (It is inside, but it comes from what is blurred beyond.)
            Soft::Inner { blur: far, .. } | Soft::Feather { radius: far } => far * 1.5,
        }
    }
}

/// Makes the picture of what is made of `items`, in their coordinates. `None`: it cannot.
pub type Make<'m> = &'m dyn Fn(&[DrawItem], &Soft) -> Option<DrawItem>;

pub fn is_soft(effect: &Set) -> bool {
    is_soft_name(effect.name)
}

pub fn is_soft_name(effect: &str) -> bool {
    [SHADOW, OUTER_GLOW, INNER_GLOW, FEATHER, GAUSSIAN_BLUR].contains(&effect)
}

/// How many points a pixel of the pictures is.
pub fn pixel(resolution: f64) -> f64 {
    72.0 / resolution.clamp(1.0, 2400.0)
}

/// `items` after `effect`; `resolution`: of the drawing's effects, pixels an inch.
pub(super) fn done(
    mut items: Vec<DrawItem>,
    effect: &Set,
    resolution: f64,
    make: Make<'_>,
) -> Vec<DrawItem> {
    let blur = effect.get("blur");
    let color = ["red", "green", "blue"].map(|c| effect.get(c));
    let seen = |item: DrawItem| {
        let blend = BLENDS.get(effect.get("blnd") as usize);
        let blend = blend.copied().unwrap_or(BlendMode::Normal);
        DrawItem::Layer(LayerDraw::new(effect.get("opac") as f32, blend, vec![item]))
    };
    match effect.name {
        SHADOW | OUTER_GLOW => {
            let dark = effect.name == SHADOW && effect.get("csrc") > 0.5;
            let by = effect.get("dark") / 100.0;
            let what = match dark {
                true => Soft::Dark { blur, by },
                false => Soft::Cast { blur, color },
            };
            let Some(mut cast) = make(&items, &what) else {
                return items;
            };
            if effect.name == SHADOW {
                let by = (effect.get("horz"), effect.get("vert"));
                crate::scene::place_item(&mut cast, Affine::translate(by));
            }
            items.insert(0, seen(cast));
            items
        }
        INNER_GLOW => {
            let middle = effect.get("gtyp") < 0.5;
            let what = Soft::Inner {
                blur,
                color,
                middle,
            };
            items.extend(make(&items, &what).map(seen));
            items
        }
        FEATHER => {
            let radius = effect.get("Radius");
            make(&items, &Soft::Feather { radius }).map_or(items, |one| vec![one])
        }
        // (Its radius is in pixels.)
        _ => {
            let blur = blur * pixel(resolution);
            make(&items, &Soft::Blur { blur }).map_or(items, |one| vec![one])
        }
    }
}

/// How large a picture of `area` is, and how many pixels a point of it has; none is of more than
/// `most` pixels, or longer than 65535.
pub fn size(area: Rect, resolution: f64, most: f64) -> ([u32; 2], f64) {
    let scale = 1.0 / pixel(resolution);
    let pixels = area.area() * scale * scale;
    let scale = scale * (most / pixels.max(1.0)).sqrt().min(1.0);
    let scale = scale.min(65535.0 / area.width().max(area.height()));
    let side = |v: f64| (v * scale).ceil().max(1.0) as u32;
    ([side(area.width()), side(area.height())], scale)
}
