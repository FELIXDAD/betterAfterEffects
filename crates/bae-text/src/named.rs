//! A text's fonts as After Effects has to be told them.

use bae_model::TextDocument;
use icu_properties::{
    CodePointMapData, CodePointSetData,
    props::{DefaultIgnorableCodePoint, GeneralCategory},
};

use crate::fonts::{FontSystem, postscript_name};
use crate::layout_text;

/// After Effects' own font, where it puts emoji (26.2.1): it draws
/// nothing of the systems'.
pub(crate) const EMOJI: &str = "EmojiOneColor";

/// Gives each character of `doc` the font it is drawn with, by its PostScript
/// name ([`FontSystem::postscript_name`]): one its own font has no glyph for
/// (Chinese in Arial) the font BAE shows it with, and the faux styles it shows
/// it in where that font is not as bold or slanted (Arial Bold). After Effects
/// finds a font as one types, and draws nothing for such a character in a file.
/// Names of fonts that are not installed stay as they are and go to `missing`.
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
    let mut names: Vec<Option<(String, [bool; 2])>> = vec![None; chars.len()];
    let mut faux = vec![[false; 2]; chars.len()];
    for f in &layout.faux {
        faux[f.source.clone()].fill([f.bold, f.italic]);
    }
    for run in &layout.runs {
        let Some(name) = postscript_name(run.font.data.as_ref(), run.font.index) else {
            continue;
        };
        let Some(name) = for_after_effects(fonts, &name) else {
            continue;
        };
        for glyph in run.glyphs.iter().filter(|g| g.id != 0) {
            let drawn = layout.chars.get(glyph.char_index);
            for i in drawn.into_iter().flat_map(|c| c.source.clone()) {
                if lacking.get(i) == Some(&true) {
                    names[i] = Some((name.clone(), faux[i]));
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
        if let Some((name, [bold, italic])) = names[start].take() {
            doc.edit_styles(start..end, |style| {
                style.font.clone_from(&name);
                style.faux_bold |= bold;
                style.faux_italic |= italic;
            });
        }
        start = end;
    }
}

/// The name of the font to write for what the system draws with `name`; `None`
/// when After Effects would not find any.
fn for_after_effects(fonts: &mut FontSystem, name: &str) -> Option<String> {
    // macOS falls back to hidden copies of some of its fonts, Windows to the
    // interface's of its Chinese ones: the same glyphs in lines less high.
    let known = name
        .trim_start_matches('.')
        .replace("MicrosoftYaHeiUI", "MicrosoftYaHei")
        .replace("MicrosoftJhengHeiUI", "MicrosoftJhengHei");
    let mut installed = |name: &str| fonts.postscript_name(name).as_deref() == Some(name);
    let found = [known.as_str(), name]
        .into_iter()
        .find(|n| !n.starts_with('.') && installed(n))?;
    Some(match found {
        "AppleColorEmoji" | "SegoeUIEmoji" => EMOJI.to_owned(),
        name => name.to_owned(),
    })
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
    /// as it was; what the text's own font has stays there. A font that is not
    /// as bold or slanted has faux styles for it, and all is drawn as it was.
    #[test]
    fn characters_are_under_fonts_that_have_them() {
        let mut fonts = FontSystem::new();
        for (font, own) in [
            ("Arial", "ArialMT"),
            ("Arial-BoldMT", "Arial-BoldMT"),
            ("Arial-ItalicMT", "Arial-ItalicMT"),
            ("Arial-BoldItalicMT", "Arial-BoldItalicMT"),
        ] {
            if fonts.postscript_name(font).as_deref() == Some(own) {
                named_as_drawn(&mut fonts, font, own);
            }
        }

        let mut doc = TextDocument::new("Ab", "No Such Font 26", 40.0);
        let mut missing = Vec::new();
        name_fonts(&mut fonts, &mut doc, |font| missing.push(font.to_owned()));
        assert_eq!(missing, ["No Such Font 26"]);
        assert_eq!(doc, TextDocument::new("Ab", "No Such Font 26", 40.0));
    }

    fn named_as_drawn(fonts: &mut FontSystem, font: &str, own: &str) {
        let text = "中文 Ab👍🏽，é\n한국어 かなไทย مرحبا";
        let chars: Vec<char> = text.chars().collect();
        let mut doc = TextDocument::new(text, font, 40.0);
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
        name_fonts(fonts, &mut doc, |font| panic!("{font}"));
        for (i, ch) in chars.iter().enumerate() {
            let font = doc.style_at(i).font.as_str();
            let missing = fonts.without_glyph(own, &[*ch]);
            assert_eq!(font == own, missing.is_empty(), "{ch}: {font}");
            assert!(!font.starts_with('.'), "{font}");
            let without = fonts.without_glyph(font, &[*ch]);
            assert!(without.is_empty(), "{ch} in {font}");
            assert_eq!(font == EMOJI, "👍🏽".contains(*ch), "{ch}: {font}");
            let mut style = doc.style_at(i).clone();
            style.font.clone_from(&before.style_at(i).font);
            if font != own {
                (style.faux_bold, style.faux_italic) = (false, false);
            }
            assert_eq!(&style, before.style_at(i), "{ch}");
        }
        // The fonts Chinese falls back to: not the interface's.
        let chinese = if cfg!(windows) {
            "MicrosoftYaHei"
        } else {
            "PingFangSC-Regular"
        };
        if own == "ArialMT" && fonts.postscript_name(chinese).is_some() {
            assert_eq!(doc.style.font, chinese);
        }
        // It is drawn as it was, where the font After Effects has is not here too.
        let drawn = |fonts: &mut FontSystem, doc: &TextDocument| {
            let mut doc = doc.clone();
            doc.box_size = Some([600.0, 500.0]);
            let layout = layout_text(fonts, &doc);
            let mut glyphs = Vec::new();
            for run in &layout.runs {
                let font = postscript_name(run.font.data.as_ref(), run.font.index);
                let font = font.and_then(|name| for_after_effects(fonts, &name));
                let faux = [run.embolden, run.skew_degrees].map(|v| (v * 100.0) as i64);
                for g in &run.glyphs {
                    let at = [g.x, g.y].map(|v| (v * 100.0).round() as i64);
                    glyphs.push((g.char_index, g.id, at, faux, font.clone()));
                }
            }
            glyphs.sort();
            glyphs
        };
        let (was, is) = (drawn(fonts, &before), drawn(fonts, &doc));
        assert!(was.len() > 15);
        for (was, is) in was.iter().zip(&is) {
            assert_eq!(was, is);
        }
        assert_eq!(was.len(), is.len());
        // The same again: nothing is left to do.
        let named = doc.clone();
        name_fonts(fonts, &mut doc, |font| panic!("{font}"));
        assert_eq!(doc, named);
    }
}
