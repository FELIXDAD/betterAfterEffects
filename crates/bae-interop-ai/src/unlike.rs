//! What of the artwork is not here as it is in Illustrator, for whoever tells the user.

use bae_vector::kurbo::{BezPath, Point, Rect, Shape as _, flatten};
use bae_vector::path::to_bez_path;
use bae_vector::{BlendMode, Brush, FillRule, PaintKind};

use crate::doc::{AiGroup, AiItem, AiLayer, AiPath};
use crate::native::extent;

/// A difference, and the object that has it, if that has a name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Unlike {
    pub what: Difference,
    pub object: Option<String>,
}

impl Unlike {
    pub(crate) fn new(what: Difference, object: Option<String>) -> Self {
        Unlike { what, object }
    }
}

macro_rules! differences {
    ($($(#[$doc:meta])* $name:ident: $text:literal,)*) => {
        /// The kinds of [`Unlike`].
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum Difference {
            $($(#[$doc])* $name,)*
        }

        impl Difference {
            pub const ALL: &[Difference] = &[$(Difference::$name,)*];

            /// What is said about the object, in English.
            pub fn text(self) -> &'static str {
                match self {
                    $(Difference::$name => $text,)*
                }
            }
        }
    };
}

differences! {
    /// Of the whole document. Illustrator does so with artboards larger than 16383 points.
    LargeCanvas: "Illustrator keeps documents with very large artboards at a tenth of their size, and so it is here. At a scale of 1000 % it has its full size.",
    OpacityMask: "An opacity mask is missing (feathers and inner glows are made with one, too): all of the object is shown.",
    GroupBlending: "Its blending mode reaches only what is in the same group.",
    Knockout: "The knockout group is an ordinary group.",
    Pattern: "The pattern is grey.",
    PatternBlending: "The blending modes in the pattern reach only what is in the pattern.",
    Mesh: "The gradient mesh or freeform gradient is a single color.",
    Clip: "Of clipping masks inside one another not all count.",
    SlantedImage: "The slanted picture is upright.",
    Dashes: "The dashed gradient stroke is solid.",
    StretchedStroke: "The stretched stroke is equally wide all around.",
    Image: "A picture is missing.",
    Letters: "Some letters could not be read.",
    TextFrame: "The fill and stroke of the text frame are missing.",
    TextColumns: "The columns or rows of the text are one.",
    TextShape: "The text frame is a rectangle.",
    TextWrap: "Text runs across the object instead of around it.",
    TextTurned: "Letters turned by themselves are upright.",
    TextLines: "Underlines and strikethroughs are missing.",
    TextTabs: "Tab stops are in other places.",
    TextList: "Bullets and numbers are missing.",
    TextFeatures: "OpenType features (ligatures, swashes, fractions, proportional metrics) are missing.",
    TextAxes: "The variable font has its default weight and width.",
    TextPattern: "The pattern on the text is black.",
    Effect: "An effect is missing or looks different.",
    Gradient: "The gradient ends where it would begin again.",
}

/// The objects in groups and patterns of `layers` that blend with what is below the group: here
/// only with what is in it. `own_layers`: whether every object of a layer is a layer.
pub(crate) fn blended(layers: &[AiLayer], own_layers: bool) -> Vec<Unlike> {
    /// Nobody reads more than this.
    const MOST: usize = 1000;
    let objects =
        (layers.iter().enumerate()).flat_map(|(n, l)| l.items.iter().map(move |i| (n, i)));
    let all: Vec<(usize, &AiItem)> = objects.collect();
    let mut found = Vec::new();
    for (at, (_, item)) in all.iter().enumerate() {
        let mut out = Vec::new();
        match item {
            AiItem::Group(group) => inside(group, group.name.as_deref(), &mut out),
            AiItem::Image(image) if image.blends => {
                out.push(Found::pattern(item, item.name()));
            }
            _ => {}
        }
        found.extend(out.into_iter().map(|found| (at, found)));
        if found.len() > MOST {
            break;
        }
    }
    if found.is_empty() {
        return Vec::new();
    }
    let areas: Vec<Option<Rect>> = all.iter().map(|(_, i)| extent(i, false)).collect();
    let reaches = |(at, found): &(usize, Found<'_>)| {
        let area = extent(found.item, false).unwrap_or_default();
        let mut below = at + 1..all.len();
        found.sure
            || below.any(|i| {
                (own_layers || all[i].0 != all[*at].0)
                    && areas[i].is_some_and(|o| o.intersect(area).area() > 0.0)
            })
    };
    let found = found.into_iter().take(MOST).filter(reaches);
    found
        .map(|(_, found)| Unlike::new(found.what, found.name.map(Into::into)))
        .collect()
}

struct Found<'i> {
    item: &'i AiItem,
    /// Its own, or that of what it is in.
    name: Option<&'i str>,
    what: Difference,
    /// Also where there is nothing below what it is in.
    sure: bool,
}

impl<'i> Found<'i> {
    fn pattern(item: &'i AiItem, name: Option<&'i str>) -> Self {
        Found {
            item,
            name,
            what: Difference::PatternBlending,
            sure: false,
        }
    }
}

/// Whether one of `items`, which a pattern repeats, blends with what is below the pattern.
pub(crate) fn blends(items: &[AiItem]) -> bool {
    let mut out = Vec::new();
    among(items, None, &mut out);
    !out.is_empty()
}

/// The items in `group` that blend with something else than what is in it.
fn inside<'i>(group: &'i AiGroup, name: Option<&'i str>, out: &mut Vec<Found<'i>>) {
    if !group.hidden && !group.isolated {
        among(&group.items, name, out);
    }
}

fn among<'i>(items: &'i [AiItem], name: Option<&'i str>, out: &mut Vec<Found<'i>>) {
    for (i, item) in items.iter().enumerate() {
        let (blend, hidden) = match item {
            AiItem::Group(g) => (g.blend, g.hidden),
            AiItem::Path(p) => (p.blend, p.hidden),
            AiItem::Text(t) => (t.blend, t.hidden),
            AiItem::Image(i) => (i.blend, i.hidden),
        };
        if hidden {
            continue;
        }
        let own = item.name().or(name);
        if blend != BlendMode::Normal && !as_normal(item, blend) && !covers(&items[i + 1..], item) {
            out.push(Found {
                item,
                name: own,
                what: Difference::GroupBlending,
                sure: false,
            });
        }
        let first = out.len();
        match item {
            AiItem::Group(g) => inside(g, own, out),
            AiItem::Image(image) if image.blends => out.push(Found::pattern(item, own)),
            _ => {}
        }
        // (Nor does a pattern blend with a colour under it, as graphic styles have.)
        for found in &mut out[first..] {
            if found.what == Difference::PatternBlending && !found.sure {
                let area = extent(found.item, false).unwrap_or_default();
                let mut below = items[i + 1..].iter().filter_map(|i| extent(i, false));
                found.sure = below.any(|b| b.intersect(area).area() > 0.0);
            }
        }
    }
}

/// Whether `blend` does to anything below `item` what [`BlendMode::Normal`] does: as for the
/// usual shadow, which is black.
fn as_normal(item: &AiItem, blend: BlendMode) -> bool {
    let only: u8 = match blend {
        BlendMode::Multiply | BlendMode::Darken => 0,
        BlendMode::Screen | BlendMode::Lighten => 255,
        _ => return false,
    };
    match item {
        AiItem::Path(p) => p.paints.iter().all(|p| match &p.brush {
            Brush::Solid([rgb @ .., _]) => rgb.iter().all(|v| *v == f32::from(only) / 255.0),
            Brush::Gradient(_) => false,
        }),
        AiItem::Image(i) => i.pixels.as_ref().is_some_and(|p| {
            let mut pixels = p.as_chunks::<4>().0.iter();
            pixels.all(|[rgb @ .., a]| *a == 0 || rgb.iter().all(|v| *v == only))
        }),
        AiItem::Group(_) | AiItem::Text(_) => false,
    }
}

/// Whether one of `below` is an opaque shape that all of `item` lies on: nothing below that
/// shows through.
fn covers(below: &[AiItem], item: &AiItem) -> bool {
    /// Looking further is slower than it is worth.
    const LOOKED_AT: usize = 100;
    let mut points = Vec::new();
    outline(item, &mut points);
    // (A copy of the shape lies on it, too: not quite up to its edge.)
    let middle = points.iter().fold(Point::ZERO, |sum, p| sum + p.to_vec2());
    let middle = (middle.to_vec2() / points.len().max(1) as f64).to_point();
    points.iter_mut().for_each(|p| *p = middle.lerp(*p, 0.98));
    let holds = |path: &AiPath| {
        let rule = path.paints.iter().find_map(|p| match (&p.kind, &p.brush) {
            (PaintKind::Fill(rule), Brush::Solid([.., a])) if a * p.opacity as f32 >= 1.0 => {
                Some(*rule)
            }
            _ => None,
        });
        let plain = !path.hidden && path.opacity >= 1.0 && path.blend == BlendMode::Normal;
        let Some(rule) = rule.filter(|_| plain) else {
            return false;
        };
        let shape: BezPath = path.subpaths.iter().flat_map(to_bez_path).collect();
        points.iter().all(|p| match rule {
            FillRule::NonZero => shape.winding(*p) != 0,
            FillRule::EvenOdd => shape.winding(*p) % 2 != 0,
        })
    };
    fn any(items: &[AiItem], left: &mut usize, holds: &impl Fn(&AiPath) -> bool) -> bool {
        items.iter().any(|item| {
            *left = left.saturating_sub(1);
            match item {
                _ if *left == 0 => false,
                AiItem::Path(p) => holds(p),
                AiItem::Group(g) => {
                    let plain = g.opacity >= 1.0 && g.blend == BlendMode::Normal && !g.hidden;
                    plain && g.clip.is_none() && any(&g.items, left, holds)
                }
                _ => false,
            }
        })
    }
    !points.is_empty() && any(below, &mut { LOOKED_AT }, &holds)
}

/// Points around `item`.
fn outline(item: &AiItem, out: &mut Vec<Point>) {
    match item {
        AiItem::Path(p) => {
            for path in &p.subpaths {
                flatten(to_bez_path(path), 1.0, |e| out.extend(e.end_point()));
            }
        }
        AiItem::Group(g) => g.items.iter().for_each(|i| outline(i, out)),
        _ => {
            let area = extent(item, false).unwrap_or_default();
            out.extend([area.origin(), Point::new(area.x1, area.y0)]);
            out.extend([Point::new(area.x0, area.y1), Point::new(area.x1, area.y1)]);
        }
    }
}
