//! Texts in boxes: what these are like, and texts that get one or lose it.

use bae_model::{BoxAlign, FirstBaseline, TextDocument};
use serde::Deserialize;

use super::art::delete;
use super::*;
use crate::place::Placed;
use crate::query;
use bae_vector::kurbo::Affine;

fn text_of(stage: &Stage, art: &PrimPath) -> Option<TextDocument> {
    match stage.prim(art)?.value("text:source")? {
        Value::TextDocument(text) => Some((**text).clone()),
        _ => None,
    }
}

pub struct SetTextBox;

#[derive(Default, Deserialize, JsonSchema)]
pub struct SetTextBoxParams {
    /// Texts; of groups and layers all texts in boxes that are in them. What is left out stays.
    pub objects: Vec<PrimPath>,
    #[serde(default)]
    pub width: Option<f64>,
    #[serde(default)]
    pub height: Option<f64>,
    /// Room inside each edge, in points.
    #[serde(default)]
    pub inset: Option<f64>,
    #[serde(default)]
    pub first_baseline: Option<FirstBaseline>,
    /// The first baseline is at least this far from the top.
    #[serde(default)]
    pub first_baseline_min: Option<f64>,
    /// Where its lines are up and down.
    #[serde(default)]
    pub align: Option<BoxAlign>,
}

impl Command for SetTextBox {
    type Params = SetTextBoxParams;
    type Output = ();
    const ID: &'static str = "art.set_text_box";
    const TITLE: &'static str = "Area Type Options";
    const DESCRIPTION: &'static str = "Change the boxes of texts of a drawing: width and height, the room inside, where the first baseline is and how the lines lie up and down.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let numbers = [p.width, p.height, p.inset, p.first_baseline_min];
        let numbers: Vec<f64> = numbers.into_iter().flatten().collect();
        finite("the box", &numbers)?;
        if numbers.iter().any(|v| *v < 0.0) || p.width == Some(0.0) || p.height == Some(0.0) {
            return Err(fail("the box of a text has a size"));
        }
        let mut open = p.objects;
        while let Some(art) = open.pop() {
            require_art(tx.stage(), &art)?;
            let Some(was) = text_of(tx.stage(), &art) else {
                open.extend(query::artwork(tx.stage(), &art));
                continue;
            };
            let Some([width, height]) = was.box_size else {
                continue;
            };
            let mut now = was.clone();
            now.box_size = Some([p.width.unwrap_or(width), p.height.unwrap_or(height)]);
            let own = &mut now.text_box;
            own.inset = p.inset.unwrap_or(own.inset);
            own.first_baseline = p.first_baseline.unwrap_or(own.first_baseline);
            own.first_baseline_min = p.first_baseline_min.unwrap_or(own.first_baseline_min);
            own.align = p.align.unwrap_or(own.align);
            if now != was {
                set(tx, &art, "text:source", Value::TextDocument(Box::new(now)))?;
            }
        }
        Ok(())
    }
}

pub struct ConvertText;

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct ConvertedText {
    pub art: PrimPath,
    /// The text as it is then: in a box (`box_size`), or in lines that begin at its origin.
    pub source: Box<TextDocument>,
    /// How far its origin goes, in its own coordinates.
    #[serde(default, rename = "move")]
    pub by: [f64; 2],
}

#[derive(Deserialize, JsonSchema)]
pub struct ConvertTextParams {
    pub texts: Vec<ConvertedText>,
}

impl Command for ConvertText {
    type Params = ConvertTextParams;
    type Output = ();
    const ID: &'static str = "art.convert_text";
    const TITLE: &'static str = "Convert Type";
    const DESCRIPTION: &'static str = "Make text in a box of a drawing one that begins at a point, or the other way round. Whoever asks says what becomes of the lines: that needs the fonts.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for ConvertedText { art, source, by } in p.texts {
            require_art(tx.stage(), &art)?;
            finite("the place of a text", &by)?;
            let view = tx.stage().require_prim(&art)?;
            let kind = view.value("text:kind").and_then(Value::as_str);
            if kind == Some("path") || text_of(tx.stage(), &art).is_none() {
                return Err(fail(format!("{art} is no text of lines")));
            }
            let own = Placed::of(&view).matrix();
            // (The shape it is in is no more.)
            let inside: Vec<PrimPath> = tx.stage().children(&art);
            for path in inside {
                if tx
                    .stage()
                    .prim(&path)
                    .is_some_and(|v| v.is_a(&PrimType::ART_PATH))
                {
                    delete(tx, &path)?;
                }
            }
            let had = kind.is_some_and(|kind| kind != "point");
            set(tx, &art, "text:source", Value::TextDocument(source))?;
            if had {
                set(tx, &art, "text:kind", Value::Enum("point".into()))?;
            }
            if by != [0.0; 2] {
                let moved = own * Affine::translate((by[0], by[1])) * own.inverse();
                shift(tx, &art, moved)?;
            }
        }
        Ok(())
    }
}
