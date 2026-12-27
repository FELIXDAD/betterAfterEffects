//! What a text says.

use super::*;
use crate::query;
use std::ops::Range;

use bae_model::{TextDocument, TextReplacement};
use bae_text::TextStyleChange;
use serde::Deserialize;

pub struct SetArtText;

#[derive(Deserialize, JsonSchema)]
pub struct SetArtTextParams {
    pub art: PrimPath,
    /// Its characters (line breaks as `\n`).
    #[serde(default)]
    pub text: String,
    /// How the old ones became these, where they were typed: the others keep their styles.
    #[serde(default)]
    pub edits: Vec<TextReplacement>,
    /// Another box for text in a box: its top left corner in the text's own coordinates, and its
    /// size.
    #[serde(default)]
    pub text_box: Option<([f64; 2], [f64; 2])>,
    /// Or all of it with its styles: what else changed about it meanwhile is gone. (`text` and
    /// `edits` do not count.)
    #[serde(default)]
    pub source: Option<Box<TextDocument>>,
}

impl Command for SetArtText {
    type Params = SetArtTextParams;
    type Output = ();
    const ID: &'static str = "art.set_text";
    const TITLE: &'static str = "Edit Text";
    const DESCRIPTION: &'static str = "Replace the characters of a text of a drawing and keep its style; or give it another box to run in.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        require_art(tx.stage(), &p.art)?;
        let view = tx.stage().require_prim(&p.art)?;
        let Some(Value::TextDocument(was)) = view.value("text:source") else {
            return Err(fail(format!("{} is not a text", p.art)));
        };
        let mut now = match p.source {
            Some(source) => *source,
            None => was.retyped(&p.text, &p.edits),
        };
        if let Some((at, size)) = p.text_box {
            finite("the box", &[at, size].concat())?;
            if size.iter().any(|v| *v <= 0.0) {
                return Err(fail("the box of a text has a size"));
            }
            (now.box_position, now.box_size) = (Some(at), Some(size));
        }
        if now != **was {
            set(
                tx,
                &p.art,
                "text:source",
                Value::TextDocument(Box::new(now)),
            )?;
        }
        Ok(())
    }
}

pub struct SetArtTextStyle;

#[derive(Deserialize, JsonSchema)]
pub struct SetArtTextStyleParams {
    /// Texts; of groups and layers all texts in them.
    pub objects: Vec<PrimPath>,
    /// Which characters (default all); for paragraphs those these are in.
    #[serde(default)]
    pub range: Option<Range<usize>>,
    pub style: TextStyleChange,
}

impl Command for SetArtTextStyle {
    type Params = SetArtTextStyleParams;
    type Output = ();
    const ID: &'static str = "art.set_text_style";
    const TITLE: &'static str = "Text Style";
    const DESCRIPTION: &'static str = "Change the characters' and paragraphs' style of texts of a drawing: font, size, leading, tracking, color, alignment, indents. What is left out stays.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let mut open = p.objects;
        open.reverse();
        while let Some(art) = open.pop() {
            require_art(tx.stage(), &art)?;
            let view = tx.stage().require_prim(&art)?;
            let Some(Value::TextDocument(was)) = view.value("text:source") else {
                open.extend(query::artwork(tx.stage(), &art));
                continue;
            };
            let mut now = (**was).clone();
            p.style
                .apply(&mut now, p.range.clone().unwrap_or(0..usize::MAX));
            if now != **was {
                set(tx, &art, "text:source", Value::TextDocument(Box::new(now)))?;
            }
        }
        Ok(())
    }
}
