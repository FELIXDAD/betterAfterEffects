//! The colors of several objects at once: which there are, and who is between whom where they blend.

use std::collections::HashSet;

use bae_model::{PrimPath, PrimType, PrimView, Stage, TextDocument, Value};
use bae_vector::kurbo::Affine;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::look::{self, attr};
use crate::{place, query, shape, swatches};

/// A color, and its inks where it has some.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Tone {
    /// Red, green and blue, 0 to 1.
    pub color: [f64; 3],
    /// Cyan, magenta, yellow and black, 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink: Option<[f64; 4]>,
}

impl Tone {
    pub fn of(color: Option<&Value>, ink: Option<&Value>) -> Self {
        Tone {
            color: match color {
                Some(Value::Color([r, g, b, _])) => [*r, *g, *b],
                _ => [0.0; 3],
            },
            ink: match ink {
                Some(Value::FloatList(ink)) => ink.as_slice().try_into().ok(),
                _ => None,
            },
        }
    }

    /// To find it among others. (To a millionth: a color that was written and read is the same.)
    pub(crate) fn key(&self) -> [i64; 7] {
        let ink = self.ink.unwrap_or([-1.0; 4]);
        let [r, g, b] = self.color;
        let [c, m, y, k] = ink;
        [r, g, b, c, m, y, k].map(|v| (v * 1e6).round() as i64)
    }

    /// So much of it, 0 to 1: the rest is paper.
    pub fn tint(&self, part: f64) -> Self {
        Tone {
            color: self.color.map(|v| 1.0 - (1.0 - v) * part),
            ink: self.ink.map(|ink| ink.map(|v| v * part)),
        }
    }

    /// `part` of the way to `other`. Inks where both have some.
    pub fn toward(&self, other: &Tone, part: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * part;
        Tone {
            color: std::array::from_fn(|i| mix(self.color[i], other.color[i])),
            ink: self
                .ink
                .zip(other.ink)
                .map(|(a, b)| std::array::from_fn(|i| mix(a[i], b[i]))),
        }
    }
}

/// `objects` and all that is in them, topmost first, but for what is locked or only drawn (an
/// effect, a blend).
pub(crate) fn free(stage: &Stage, objects: &[PrimPath]) -> Vec<PrimPath> {
    let mut out = Vec::new();
    let mut open: Vec<PrimPath> = objects.iter().rev().cloned().collect();
    while let Some(art) = open.pop() {
        let Some(view) = stage.prim(&art) else {
            continue;
        };
        if view.value("locked") == Some(&Value::Bool(true)) {
            continue;
        }
        let live = view.value("live:kind").and_then(Value::as_str);
        if live.is_none_or(|kind| kind == "none") {
            open.extend(query::artwork(stage, &art).into_iter().rev());
        }
        out.push(art);
    }
    out
}

/// What objects are painted with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tones {
    /// Every color, each once, in the order they are found; also of gradients and letters.
    pub colors: Vec<Tone>,
    /// The global and spot colors.
    pub swatches: Vec<PrimPath>,
}

/// The colors of the stops of a gradient.
pub(crate) fn stops(view: &PrimView<'_>, item: &str) -> Vec<Tone> {
    let of = |what: &str| view.value(&attr(item, what));
    let Some(Value::FloatList(list)) = of("colors") else {
        return Vec::new();
    };
    let count = of("color_stops").and_then(Value::as_f64).unwrap_or(2.0) as usize;
    let inks = match of("color_inks") {
        Some(Value::FloatList(inks)) => inks.as_chunks::<4>().0,
        _ => &[],
    };
    let all = list.as_chunks::<4>().0.iter().take(count).enumerate();
    all.map(|(i, [_, r, g, b])| Tone {
        color: [*r, *g, *b],
        ink: inks.get(i).copied(),
    })
    .collect()
}

/// The colors of the letters of a text, one after the other.
fn letters(text: &TextDocument) -> impl Iterator<Item = [f64; 4]> {
    let styles = std::iter::once(&text.style).chain(text.runs.iter().map(|run| &run.style));
    styles.flat_map(|style| std::iter::once(style.fill_color).chain(style.stroke_color))
}

pub fn of(stage: &Stage, objects: &[PrimPath]) -> Tones {
    let mut out = Tones::default();
    let (mut known, mut known_swatches) = (HashSet::new(), HashSet::new());
    for art in free(stage, objects) {
        let Some(view) = stage.prim(&art) else {
            continue;
        };
        let mut found = Vec::new();
        for item in look::items(&view) {
            let of = |what: &str| view.value(&attr(&item, what));
            match of("kind").and_then(Value::as_str) {
                Some("color") => found.push(Tone::of(of("color"), of("ink"))),
                Some("gradient") => found.extend(stops(&view, &item)),
                Some("swatch") => {
                    let swatch = of("swatch").and_then(Value::as_prim_ref);
                    if let Some(swatch) = swatch.filter(|s| known_swatches.insert((*s).clone())) {
                        out.swatches.push(swatch.clone());
                    }
                }
                _ => {}
            }
        }
        if let Some(Value::TextDocument(text)) = view.value("text:source") {
            let all = letters(text).filter(|c| c[3] > 0.0);
            found.extend(all.map(|c| Tone::of(Some(&Value::Color(c)), None)));
        }
        found.retain(|tone| known.insert(tone.key()));
        out.colors.append(&mut found);
    }
    out
}

/// The way colors go from one object to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Along {
    /// From the topmost to the lowest.
    Depth,
    /// From the top down, by the middles of them.
    Down,
    /// From the left to the right.
    Across,
}

/// Blends the fills of the paths in `objects` from the first of them to the last: each that is
/// between them, and its color. Without three, or with a compound path, Illustrator blends nothing.
pub fn blended(stage: &Stage, objects: &[PrimPath], along: Along) -> Vec<(PrimPath, Tone)> {
    let mut paths = Vec::new();
    for art in free(stage, objects) {
        let Some(view) = stage.prim(&art).filter(|v| v.is_a(&PrimType::ART_PATH)) else {
            continue;
        };
        match shape::outline(&view) {
            Some(outline) if outline.contours.len() > 1 => return Vec::new(),
            None => continue,
            Some(_) => {}
        }
        let kind = view.value("fill:kind").and_then(Value::as_str);
        if kind.is_none_or(|kind| kind == "none") {
            continue;
        }
        let whole = art.parent().map(|p| place::in_drawing(stage, &p));
        let area = place::bounds(stage, &art, whole.unwrap_or(Affine::IDENTITY));
        let middle = area.map(|area| area.center()).unwrap_or_default();
        paths.push((art, middle));
    }
    match along {
        Along::Depth => {}
        Along::Down => paths.sort_by(|a, b| a.1.y.total_cmp(&b.1.y)),
        Along::Across => paths.sort_by(|a, b| a.1.x.total_cmp(&b.1.x)),
    }
    let fill = |path: &PrimPath| {
        let view = stage.prim(path)?;
        let of = |what: &str| view.value(&attr("fill", what));
        match of("kind").and_then(Value::as_str)? {
            "color" => Some(Tone::of(of("color"), of("ink"))),
            "swatch" => {
                let (color, ink) = swatches::color(stage, &view, "fill");
                let tint = of("tint").and_then(Value::as_f64).unwrap_or(100.0);
                Some(Tone::of(color.as_ref(), ink.as_ref()).tint(tint / 100.0))
            }
            _ => None,
        }
    };
    let [first, .., last] = paths.as_slice() else {
        return Vec::new();
    };
    let Some((from, to)) = fill(&first.0).zip(fill(&last.0)) else {
        return Vec::new();
    };
    let count = (paths.len() - 1) as f64;
    let between = paths.into_iter().enumerate().skip(1);
    let mut out: Vec<_> = between
        .map(|(i, (path, _))| (path, from.toward(&to, i as f64 / count)))
        .collect();
    out.pop();
    out
}
