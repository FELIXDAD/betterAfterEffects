//! A text's fonts as After Effects has to be told them.

use bae_model::TextDocument;
use icu_properties::{
    CodePointMapData, CodePointSetData,
    props::{DefaultIgnorableCodePoint, GeneralCategory},
};

use crate::fonts::{FontSystem, postscript_name};
use crate::layout_text;

/// After Effects' own colour font, where it puts emoji (26.2.1): it draws
/// nothing of the systems'.
pub(crate) const EMOJI: &str = "EmojiOneColor";

/// Gives each character of `doc` the font it is drawn with, by its PostScript
/// name ([`FontSystem::postscript_name`]): one its own font has no glyph for
/// (Chinese in Arial) the font BAE shows it with. After Effects does that as
/// one types, and draws nothing for such a character in a file. Names of
/// fonts that are not installed stay as they are and go to `missing`.
pub fn name_fonts(fonts: &mut FontSystem, doc: &mut TextDocument, mut missing: impl FnMut(&str)) {
    let runs = doc.runs.iter_mut().map(|r| &mut r.style);
    for style in std::iter::once(&mut doc.style).chain(runs) {
        match fonts.postscript_name(&style.font) {
            Some(name) => style.font = name,
            None if style.font.is_empty() || style.font == EMOJI => {}
            None => missing(&style.font),
        }
    }

    let chars: Vec<char> = doc.text.chars().collect();
    let mut lacking = vec![false; chars.len()];
    let starts = std::iter::once(0).chain(doc.runs.iter().map(|r| r.start));
    let ends = doc.runs.iter().map(|r| r.start).chain([chars.len()]);
    for (start, end) in starts.zip(ends) {
        let end = end.min(chars.len());
        let Some(run) = chars.get(start..end) else {
            continue;
        };
        for i in fonts.without_glyph(&doc.style_at(start).font, run) {
            lacking[start + i] = true;
        }
    }
    if !lacking.contains(&true) {
        return;
    }

    // As it is drawn, also what does not fit into its box.
    let mut whole = doc.clone();
    whole.box_size = None;
    let layout = layout_text(fonts, &whole);
    let mut names: Vec<Option<String>> = vec![None; chars.len()];
    for run in &layout.runs {
        let Some(name) = postscript_name(run.font.data.as_ref(), run.font.index) else {
            continue;
        };
        // (macOS falls back to hidden copies of some of its fonts.)
        let name = name.trim_start_matches('.');
        if fonts.postscript_name(name).as_deref() != Some(name) {
            continue;
        }
        let name = match name {
            "AppleColorEmoji" | "SegoeUIEmoji" => EMOJI,
            name => name,
        };
        for glyph in run.glyphs.iter().filter(|g| g.id != 0) {
            let drawn = layout.chars.get(glyph.char_index);
            for i in drawn.into_iter().flat_map(|c| c.source.clone()) {
                if lacking.get(i) == Some(&true) {
                    names[i] = Some(name.to_owned());
                }
            }
        }
    }
    // Joiners and accents stay with the character they belong to.
    for i in 1..chars.len() {
        if names[i].is_none() && joins(chars[i]) {
            names[i] = names[i - 1].clone();
        }
    }
    let mut start = 0;
    while start < names.len() {
        let same = names[start..].iter().take_while(|n| **n == names[start]);
        let end = start + same.count();
        if let Some(name) = names[start].take() {
            doc.edit_styles(start..end, |style| style.font.clone_from(&name));
        }
        start = end;
    }
}

/// Whether nothing is drawn for `ch` itself, whatever the font.
pub(crate) fn draws_nothing(ch: char) -> bool {
    ch.is_whitespace()
        || ch.is_control()
        || CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(ch)
}

/// Whether `ch` is part of the character before it.
fn joins(ch: char) -> bool {
    use GeneralCategory::{EnclosingMark, NonspacingMark, SpacingMark};
    let category = CodePointMapData::<GeneralCategory>::new().get(ch);
    matches!(category, EnclosingMark | NonspacingMark | SpacingMark)
        || CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(ch)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character is under a font that has it, with all else of its style
    /// as it was; what the text's own font has stays there.
    #[test]
    fn characters_are_under_fonts_that_have_them() {
        let mut fonts = FontSystem::new();
        if fonts.postscript_name("Arial").is_none() {
            return;
        }
        let text = "中文 Ab👍🏽，é\n한국어 かなไทย مرحبا";
        let chars: Vec<char> = text.chars().collect();
        let mut doc = TextDocument::new(text, "Arial", 40.0);
        doc.box_size = Some([60.0, 50.0]);
        // Styles that change within a word and within what one font has.
        for (range, size) in [(1..4, 20.0), (11..13, 31.0), (14..17, 55.0)] {
            doc.edit_styles(range, |s| {
                s.font_size = size;
                s.fill_color = [1.0, 0.5, 0.0, 1.0];
                s.stroke_color = Some([0.0, 0.0, 1.0, 1.0]);
                s.stroke_width = 3.0;
                s.tracking = size;
            });
        }
        let before = doc.clone();
        name_fonts(&mut fonts, &mut doc, |font| panic!("{font}"));
        for (i, ch) in chars.iter().enumerate() {
            let font = doc.style_at(i).font.as_str();
            let missing = fonts.without_glyph("ArialMT", &[*ch]);
            assert_eq!(font == "ArialMT", missing.is_empty(), "{ch}: {font}");
            assert!(!font.starts_with('.'), "{font}");
            let without = fonts.without_glyph(font, &[*ch]);
            assert!(without.is_empty(), "{ch} in {font}");
            assert_eq!(font == EMOJI, "👍🏽".contains(*ch), "{ch}: {font}");
            let mut style = doc.style_at(i).clone();
            style.font.clone_from(&before.style_at(i).font);
            assert_eq!(&style, before.style_at(i), "{ch}");
        }
        // The fonts Chinese falls back to: not the interface's.
        let chinese = if cfg!(windows) {
            "MicrosoftYaHei"
        } else {
            "PingFangSC-Regular"
        };
        if fonts.postscript_name(chinese).is_some() {
            assert_eq!(doc.style.font, chinese);
        }
        // The same again: nothing is left to do.
        let named = doc.clone();
        name_fonts(&mut fonts, &mut doc, |font| panic!("{font}"));
        assert_eq!(doc, named);

        let mut doc = TextDocument::new("Ab", "No Such Font 26", 40.0);
        let mut missing = Vec::new();
        name_fonts(&mut fonts, &mut doc, |font| missing.push(font.to_owned()));
        assert_eq!(missing, ["No Such Font 26"]);
        assert_eq!(doc, TextDocument::new("Ab", "No Such Font 26", 40.0));
    }
}
