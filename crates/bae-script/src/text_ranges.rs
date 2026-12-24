//! Parts of a text as scripts name them (`CharacterRange`, `ParagraphRange` and
//! `ComposedLineRange` of `text_ranges.js`), as AE 26.2.1 has them. Positions
//! count as JavaScript's strings do, in UTF-16 units.

use std::ops::Range;

use bae_model::{AutoKern, TextDocument};
use bae_text::FontSystem;
use serde_json::{Map, Value as Json, json};

use crate::convert::{text_from_js, text_to_js};

/// The characters of `text` between two positions; a position inside a
/// character takes all of it.
fn chars(text: &str, [start, end]: [usize; 2]) -> Range<usize> {
    let (mut at, mut from, mut to) = (0, None, 0);
    let mut count = 0;
    for (i, c) in text.chars().enumerate() {
        let next = at + c.len_utf16();
        if from.is_none() && next > start {
            from = Some(i);
        }
        if at < end {
            to = i + 1;
        }
        (at, count) = (next, i + 1);
    }
    let from = from.unwrap_or(count);
    from..to.max(from)
}

/// The position of character `at`.
fn position(text: &str, at: usize) -> usize {
    text.chars().take(at).map(char::len_utf16).sum()
}

fn document(args: &Json) -> Result<TextDocument, String> {
    let text = args["_doc"].as_str().ok_or("expected a text")?;
    serde_json::from_str(text).map_err(|e| e.to_string())
}

/// The characters `args._range` of `doc`; none: all of it.
pub(crate) fn range_of(args: &Map<String, Json>, doc: &TextDocument) -> Option<Range<usize>> {
    let at = |i: usize| args.get("_range")?.get(i)?.as_u64();
    Some(chars(&doc.text, [at(0)? as usize, at(1)? as usize]))
}

/// What every character of the range is alike in, by a TextDocument's names;
/// the rest is left out (`undefined`). An empty one is as the character there.
pub(crate) fn read(args: &Json) -> Result<Json, String> {
    let doc = document(args)?;
    let map = args.as_object().ok_or("expected a text")?;
    let range = range_of(map, &doc).ok_or("expected a range")?;
    let within = |start: usize| start > range.start && start < range.end;
    let styles = doc.runs.iter().map(|r| r.start).filter(|&i| within(i));
    let paragraphs = doc.paragraph_starts().into_iter().filter(|&i| within(i));
    let mut all: Option<Map<String, Json>> = None;
    let mut stroked = false;
    for at in std::iter::once(range.start).chain(styles).chain(paragraphs) {
        let style = doc.style_at(at);
        stroked |= style.stroke_color.is_some();
        let one = TextDocument {
            style: style.clone(),
            paragraph: doc.paragraph_at(at).clone(),
            ..TextDocument::new("", "", 1.0)
        };
        let Json::Object(mut one) = text_to_js(&one) else {
            continue;
        };
        // By the font, and automatic: no numbers of their own.
        if style.kerning == 0.0 && style.auto_kern != AutoKern::None {
            one.remove("kerning");
        }
        if style.leading.is_none() {
            one.remove("leading");
        }
        match &mut all {
            Some(all) => all.retain(|name, v| one.get(name) == Some(v)),
            None => all = Some(one),
        }
    }
    let mut all = all.unwrap_or_default();
    all.remove("_doc");
    if !stroked {
        all.remove("strokeColor");
    }
    let text: String = (doc.text.chars().skip(range.start).take(range.len())).collect();
    all.insert("text".into(), text.into());
    Ok(Json::Object(all))
}

/// The text with the fields of `args` written over `args._range`, or over all of
/// it.
pub(crate) fn write(args: &Json) -> Result<Json, String> {
    let map = args.as_object().ok_or("expected a text")?;
    Ok(text_to_js(&text_from_js(&document(args)?, map)))
}

/// The text with the characters of `args.from` in the place of its own in the
/// range: they bring their styles; the paragraphs stay in the target's.
pub(crate) fn paste(args: &Json) -> Result<Json, String> {
    let range = |args: &Json, doc: &TextDocument| -> Result<Range<usize>, String> {
        let map = args.as_object().ok_or("expected a text")?;
        range_of(map, doc).ok_or_else(|| "expected a range".into())
    };
    let (mut doc, from) = (document(args)?, document(&args["from"])?);
    let (to, source) = (range(args, &doc)?, range(&args["from"], &from)?);
    let text: String = (from.text.chars().skip(source.start).take(source.len())).collect();
    doc.replace_range(to.clone(), &text);
    for (i, at) in source.enumerate() {
        let style = from.style_at(at);
        let at = to.start + i;
        doc.edit_styles(at..at + 1, |s| s.clone_from(style));
    }
    Ok(text_to_js(&doc))
}

/// The lines the text is set in: where each starts and ends, and its baseline.
pub(crate) fn lines(args: &Json) -> Result<Json, String> {
    let doc = document(args)?;
    let fonts = bae_text::system_fonts();
    let mut fonts = fonts.lock();
    let layout = bae_text::layout_text(fonts.get_or_insert_with(FontSystem::new), &doc);
    let end = doc.text.chars().count();
    let starts = layout.lines.iter().map(|line| {
        let first = layout.chars.get(line.chars.clone());
        first
            .and_then(|c| Some(c.first()?.source.start))
            .unwrap_or(end)
    });
    let starts: Vec<usize> = starts.collect();
    let ends = starts.iter().skip(1).copied().chain([end]);
    let lines = starts
        .iter()
        .zip(ends)
        .map(|(&start, next)| json!([position(&doc.text, start), position(&doc.text, next)]));
    Ok(json!(lines.collect::<Vec<_>>()))
}
