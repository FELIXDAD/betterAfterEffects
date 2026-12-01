//! Edit ▸ Paste Text Formatting Only (仅粘贴文本格式, AE 25+): the character and
//! paragraph formatting of copied text applied to other characters, keeping
//! them (AE-TXT-009). `text.paste_formatting` is one undo step named like AE's
//! ("Paste Text Formatting Only"); Paste Text and Match Formatting is plain
//! text typed into the Type tool's edit, which keeps the formatting at the
//! insertion point (`text.set_text`).

use bae_model::{
    Command, CommandError, ParagraphStyle, PrimPath, TextDocument, TextStyle, Time, Transaction,
    Value,
};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::keys::{SetAt, SetAtParams};
use crate::query;
use crate::text::SOURCE;
use crate::util::ensure_unlocked;

/// The Source Text value of `layer` that is shown at key time `time` (the
/// keyframe at or before it when Source Text is animated).
pub fn document_at(stage: &bae_model::Stage, layer: &PrimPath, time: Time) -> Option<TextDocument> {
    let spec = query::attr_spec(stage, layer, SOURCE)?;
    let value = if spec.is_animated() {
        spec.keyframes
            .range(..=time)
            .next_back()
            .or_else(|| spec.keyframes.iter().next())
            .map(|(_, k)| k.value.clone())
    } else {
        spec.value.clone()
    };
    match value {
        Some(Value::TextDocument(d)) => Some(*d),
        _ => None,
    }
}

pub struct PasteTextFormatting;

#[derive(Deserialize, JsonSchema)]
pub struct PasteTextFormattingParams {
    /// Text layers to format (others are ignored).
    pub layers: Vec<PrimPath>,
    /// Comp time: a Source Text keyframe there when it is animated (default 0).
    #[serde(default)]
    pub time: Option<Time>,
    /// The characters to format, in characters of the text (AE: the selected
    /// characters); omitted formats the whole text.
    #[serde(default)]
    pub range: Option<std::ops::Range<usize>>,
    /// The copied character formatting (font, size, colours, tracking …).
    pub style: TextStyle,
    /// The copied paragraph formatting (alignment, indents, spacing); applies
    /// to the paragraphs the characters are in. Omitted keeps them.
    #[serde(default)]
    pub paragraph: Option<ParagraphStyle>,
}

impl Command for PasteTextFormatting {
    type Params = PasteTextFormattingParams;
    type Output = ();
    const ID: &'static str = "text.paste_formatting";
    const TITLE: &'static str = "Paste Text Formatting Only";
    const DESCRIPTION: &'static str = "Edit > Paste Text Formatting Only: give characters of text layers (or whole layers) the copied character and paragraph formatting; the characters stay. A Source Text keyframe at `time` when it is animated.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let layers: Vec<PrimPath> = p
            .layers
            .into_iter()
            .filter(|l| query::layer_kind(tx.stage(), l).as_deref() == Some("text"))
            .collect();
        ensure_unlocked(tx.stage(), layers.iter())?;
        let range = p.range.unwrap_or(0..usize::MAX);
        for layer in layers {
            let time = query::to_key_time(tx.stage(), &layer, p.time.unwrap_or(Time::ZERO));
            let Some(mut doc) = document_at(tx.stage(), &layer, time) else {
                continue;
            };
            let before = doc.clone();
            doc.edit_styles(range.clone(), |s| *s = p.style.clone());
            if let Some(paragraph) = &p.paragraph {
                doc.edit_paragraphs(range.clone(), |s| *s = paragraph.clone());
            }
            if doc == before {
                continue;
            }
            SetAt.run(
                tx,
                SetAtParams {
                    auto_key: false,
                    path: layer,
                    attr: SOURCE.into(),
                    time,
                    value: Value::TextDocument(Box::new(doc)),
                },
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{AuthorId, CommandRegistry, Stage};
    use serde_json::json;

    /// The copied formatting goes onto the selected characters only; the
    /// characters and the rest of the text stay.
    #[test]
    fn formatting_goes_onto_the_selected_characters() {
        let mut reg = CommandRegistry::with_builtins();
        crate::register_commands(&mut reg);
        let mut stage = Stage::new();
        let author = AuthorId::new("user:test").unwrap();
        let run = |stage: &mut Stage, id: &str, params| {
            reg.execute(stage, &author, id, params)
                .unwrap_or_else(|e| panic!("{id}: {e}"))
                .output
        };
        let comp = run(
            &mut stage,
            "comp.create",
            json!({"width": 640, "height": 360, "fps": 30}),
        );
        let text = run(
            &mut stage,
            "text.create",
            json!({"comp": comp["path"], "text": "Hello world", "position": [10.0, 50.0], "font": "ArialMT", "font_size": 40.0}),
        );
        let layer = PrimPath::new(text["path"].as_str().unwrap()).unwrap();
        let mut style = TextDocument::new("x", "TimesNewRomanPSMT", 90.0).style;
        style.fill_color = [0.0, 0.0, 1.0, 1.0];
        run(
            &mut stage,
            "text.paste_formatting",
            json!({"layers": [layer], "range": {"start": 6, "end": 11}, "style": style}),
        );
        let doc = document_at(&stage, &layer, Time::ZERO).unwrap();
        assert_eq!(doc.text, "Hello world");
        assert_eq!(doc.style_at(0).font, "ArialMT");
        assert_eq!(doc.style_at(0).font_size, 40.0);
        assert_eq!(doc.style_at(6).font, "TimesNewRomanPSMT");
        assert_eq!(doc.style_at(10).fill_color, [0.0, 0.0, 1.0, 1.0]);
    }
}
