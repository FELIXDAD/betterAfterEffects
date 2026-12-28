//! File ▸ Document Color Mode, and Edit ▸ Edit Colors ▸ Convert to CMYK and to RGB: the colors of a
//! drawing are said in inks, or only as light.

use bae_draw::ColorMode;
use bae_model::{Command, CommandError, PrimPath, PrimType, Stage, Transaction, Value, making};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::{ink_to_rgb, rgb_to_ink};

pub struct SetColorMode;

#[derive(Deserialize, JsonSchema)]
pub struct SetColorModeParams {
    pub drawing: PrimPath,
    pub mode: ColorMode,
    /// Only the colors of these objects and of what is in them; the drawing stays what it is.
    #[serde(default)]
    pub objects: Vec<PrimPath>,
}

impl Command for SetColorMode {
    type Params = SetColorModeParams;
    type Output = ();
    const ID: &'static str = "drawing.set_color_mode";
    const TITLE: &'static str = "Document Color Mode";
    const DESCRIPTION: &'static str = "Make a drawing an RGB or a CMYK one, with all its colors, swatches and gradients. In CMYK each color gets the inks that look most like it, and looks as these do; in RGB each stays as it looks. With `objects` only their colors are converted.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let is_drawing = |v: bae_model::PrimView<'_>| v.is_a(&PrimType::DRAWING);
        if !tx.stage().prim(&p.drawing).is_some_and(is_drawing) {
            return Err(CommandError::Failed(format!("{} is no drawing", p.drawing)));
        }
        let all = p.objects.is_empty();
        let mut open = if all {
            vec![p.drawing.clone()]
        } else {
            p.objects
        };
        while let Some(path) = open.pop() {
            open.extend(tx.stage().children(&path));
            for (attr, value) in changes(tx.stage(), &path, p.mode) {
                match value {
                    Some(value) => making::set(tx, &path, &attr, value)?,
                    None => tx.clear_attr(&path, &attr)?,
                }
            }
        }
        if all {
            let mode = match p.mode {
                ColorMode::Cmyk => "cmyk",
                ColorMode::Rgb => "rgb",
            };
            let mode = Value::Enum(mode.into());
            making::set(tx, &p.drawing, "color:mode", mode)?;
        }
        Ok(())
    }
}

/// The inks most like a color, and what these look like.
fn printed(color: [f64; 3]) -> ([f64; 4], [f64; 3]) {
    let ink = rgb_to_ink(color).map(|v| (v * 1e4).round() / 1e4);
    (ink, ink_to_rgb(ink))
}

/// What the attributes of `path` are in `mode`. `None`: it has that one no more.
fn changes(stage: &Stage, path: &PrimPath, mode: ColorMode) -> Vec<(String, Option<Value>)> {
    let Some(view) = stage.prim(path) else {
        return Vec::new();
    };
    // (`fill:color` has its inks in `fill:ink`, a swatch its own in `ink`.)
    let named = |attr: &str| -> Option<&'static str> {
        let own = attr.rsplit_once(':').map_or(attr, |(_, own)| own);
        ["color", "colors", "ink", "color_inks"]
            .into_iter()
            .find(|n| *n == own)
    };
    let beside = |attr: &str, own: &str, other: &str| {
        let item = &attr[..attr.len() - own.len()];
        format!("{item}{other}")
    };
    let mut out = Vec::new();
    for attr in view.attr_names() {
        let Some(own) = named(attr) else {
            continue;
        };
        match (mode, own, view.value(attr)) {
            (ColorMode::Rgb, "ink" | "color_inks", Some(_)) => out.push((attr.to_owned(), None)),
            (ColorMode::Cmyk, "color", Some(Value::Color([r, g, b, a]))) => {
                let ink = beside(attr, own, "ink");
                if view.value(&ink).is_none() {
                    let (inks, [r, g, b]) = printed([*r, *g, *b]);
                    out.push((ink, Some(Value::FloatList(inks.to_vec()))));
                    out.push((attr.to_owned(), Some(Value::Color([r, g, b, *a]))));
                }
            }
            (ColorMode::Cmyk, "colors", Some(Value::FloatList(list))) => {
                let inks = beside(attr, own, "color_inks");
                let count = view.value(&beside(attr, own, "color_stops"));
                let count = count.and_then(Value::as_f64).unwrap_or(2.0).max(0.0) as usize;
                if view.value(&inks).is_none() && list.len() >= count * 4 {
                    let mut list = list.clone();
                    let mut all = Vec::with_capacity(count * 4);
                    for stop in list.as_chunks_mut::<4>().0.iter_mut().take(count) {
                        let (ink, [r, g, b]) = printed([stop[1], stop[2], stop[3]]);
                        (stop[1], stop[2], stop[3]) = (r, g, b);
                        all.extend(ink);
                    }
                    out.push((inks, Some(Value::FloatList(all))));
                    out.push((attr.to_owned(), Some(Value::FloatList(list))));
                }
            }
            _ => {}
        }
    }
    // Letters have only what they look like.
    if let (ColorMode::Cmyk, Some(Value::TextDocument(text))) = (mode, view.value("text:source")) {
        let mut text = text.clone();
        let change = |color: &mut [f64; 4]| {
            let (_, [r, g, b]) = printed([color[0], color[1], color[2]]);
            *color = [r, g, b, color[3]];
        };
        let runs = text.runs.iter_mut().map(|run| &mut run.style);
        for style in std::iter::once(&mut text.style).chain(runs) {
            change(&mut style.fill_color);
            style.stroke_color.iter_mut().for_each(change);
        }
        if view.value("text:source") != Some(&Value::TextDocument(text.clone())) {
            out.push(("text:source".into(), Some(Value::TextDocument(text))));
        }
    }
    out
}
