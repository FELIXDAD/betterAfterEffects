//! Edit ▸ Edit Colors: colors that become others wherever they are.

use std::collections::HashMap;

use serde::Deserialize;

use super::*;
use crate::look::{attr, items};
use crate::tones::{self, Tone};

pub struct EditColors;

#[derive(Deserialize, JsonSchema)]
pub struct EditColorsParams {
    /// Objects, groups, layers: what is in them, too, but nothing that is locked.
    pub objects: Vec<PrimPath>,
    /// Which color becomes which: of fills, strokes, gradients and letters.
    #[serde(default)]
    pub colors: Vec<(Tone, Tone)>,
    /// What is painted with these swatches is painted with a color of its own then: as much of it
    /// as there was of the swatch.
    #[serde(default)]
    pub swatches: Vec<(PrimPath, Tone)>,
    /// Those of fills, and of strokes.
    #[serde(default = "yes")]
    pub fill: bool,
    #[serde(default = "yes")]
    pub stroke: bool,
}

fn yes() -> bool {
    true
}

impl Command for EditColors {
    type Params = EditColorsParams;
    type Output = ();
    const ID: &'static str = "art.edit_colors";
    const TITLE: &'static str = "Edit Colors";
    const DESCRIPTION: &'static str = "Give objects of a drawing other colors, each color another one wherever it is: in fills, strokes, gradients and letters, of all that is in groups, too. What has none of them stays.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for (_, to) in &p.colors {
            finite("a color", &to.color)?;
        }
        p.objects
            .iter()
            .try_for_each(|o| require_art(tx.stage(), o))?;
        let colors: HashMap<_, _> = p
            .colors
            .iter()
            .map(|(was, now)| (was.key(), *now))
            .collect();
        let swatches: HashMap<_, _> = p.swatches.into_iter().collect();
        for art in tones::free(tx.stage(), &p.objects) {
            let view = tx.stage().require_prim(&art)?;
            let mut to: Vec<(String, Option<Value>)> = Vec::new();
            for item in items(&view) {
                let is_stroke = item.starts_with("stroke");
                if !(if is_stroke { p.stroke } else { p.fill }) {
                    continue;
                }
                recolored(&view, &item, &colors, &swatches, &mut to);
            }
            if let Some(Value::TextDocument(text)) = view.value("text:source") {
                let mut text = text.clone();
                let mut other = false;
                let mut change = |color: &mut [f64; 4]| {
                    let was = Tone::of(Some(&Value::Color(*color)), None).key();
                    if let Some(now) = colors.get(&was) {
                        let [r, g, b] = now.color;
                        *color = [r, g, b, color[3]];
                        other = true;
                    }
                };
                let runs = text.runs.iter_mut().map(|run| &mut run.style);
                for style in std::iter::once(&mut text.style).chain(runs) {
                    if p.fill {
                        change(&mut style.fill_color);
                    }
                    if p.stroke {
                        style.stroke_color.iter_mut().for_each(&mut change);
                    }
                }
                if other {
                    to.push(("text:source".into(), Some(Value::TextDocument(text))));
                }
            }
            for (name, value) in to {
                match value {
                    Some(value) => set(tx, &art, &name, value)?,
                    None => tx.clear_attr(&art, &name)?,
                }
            }
        }
        Ok(())
    }
}

/// What an item gets for its colors. `None`: it has the attribute no more.
fn recolored(
    view: &PrimView<'_>,
    item: &str,
    colors: &HashMap<[i64; 7], Tone>,
    swatches: &HashMap<PrimPath, Tone>,
    to: &mut Vec<(String, Option<Value>)>,
) {
    let of = |what: &str| view.value(&attr(item, what));
    let mut say = |what: &str, value: Option<Value>| {
        if value.is_some() || of(what).is_some() {
            to.push((attr(item, what), value));
        }
    };
    let ink = |tone: &Tone| tone.ink.map(|ink| Value::FloatList(ink.to_vec()));
    let color = |tone: &Tone| {
        let alpha = match of("color") {
            Some(Value::Color([.., a])) => *a,
            _ => 1.0,
        };
        let [r, g, b] = tone.color;
        Some(Value::Color([r, g, b, alpha]))
    };
    match of("kind").and_then(Value::as_str) {
        Some("color") => {
            let was = Tone::of(of("color"), of("ink"));
            if let Some(now) = colors.get(&was.key()) {
                say("color", color(now));
                say("ink", ink(now));
            }
        }
        Some("swatch") => {
            let swatch = of("swatch").and_then(Value::as_prim_ref);
            if let Some(now) = swatch.and_then(|s| swatches.get(s)) {
                let tint = of("tint").and_then(Value::as_f64).unwrap_or(100.0);
                let now = now.tint(tint / 100.0);
                say("kind", Some(Value::Enum("color".into())));
                say("color", color(&now));
                say("ink", ink(&now));
                say("swatch", None);
                say("tint", None);
            }
        }
        Some("gradient") => {
            let was = tones::stops(view, item);
            let now: Vec<Tone> = (was.iter())
                .map(|tone| *colors.get(&tone.key()).unwrap_or(tone))
                .collect();
            let Some(Value::FloatList(list)) = of("colors").filter(|_| now != was) else {
                return;
            };
            let mut list = list.clone();
            for (stop, tone) in list.as_chunks_mut::<4>().0.iter_mut().zip(&now) {
                stop[1..].copy_from_slice(&tone.color);
            }
            say("colors", Some(Value::FloatList(list)));
            // (All of them have inks, or none.)
            let inks: Option<Vec<[f64; 4]>> = now.iter().map(|tone| tone.ink).collect();
            say("color_inks", inks.map(|all| Value::FloatList(all.concat())));
        }
        _ => {}
    }
}
