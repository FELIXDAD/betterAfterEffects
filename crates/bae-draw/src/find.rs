//! What is looked for in the texts of a drawing and what takes its place: letters, fonts, and
//! marks a typewriter has in place of a typesetter's.

use std::ops::Range;

use bae_model::{PrimPath, PrimType, Stage, TextDocument, TextReplacement, TextStyle, Value};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::query;

/// Letters that are looked for.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Wanted {
    pub find: String,
    /// Large and small letters are different.
    pub case: bool,
    /// Only where it is no part of a longer word.
    pub whole: bool,
}

/// The texts in `within`, a drawing or a part of one, topmost first.
pub fn texts(stage: &Stage, within: &PrimPath, hidden: bool, locked: bool) -> Vec<PrimPath> {
    fn add(stage: &Stage, art: &PrimPath, free: [bool; 2], out: &mut Vec<PrimPath>) {
        let Some(view) = stage.prim(art) else { return };
        let is = |attr: &str, v: bool| view.value(attr) == Some(&Value::Bool(v));
        if (!free[0] && is("visible", false)) || (!free[1] && is("locked", true)) {
            return;
        }
        if view.is_a(&PrimType::ART_TEXT) {
            return out.push(art.clone());
        }
        for inside in query::artwork(stage, art) {
            add(stage, &inside, free, out);
        }
    }
    let mut out = Vec::new();
    for root in query::roots(stage, within) {
        add(stage, &root, [hidden, locked], &mut out);
    }
    out
}

pub fn document(stage: &Stage, art: &PrimPath) -> Option<TextDocument> {
    match stage.prim(art)?.value("text:source")? {
        Value::TextDocument(text) => Some((**text).clone()),
        _ => None,
    }
}

/// Whether there is no end of a word between these. (Chinese has no spaces between words.)
fn are_one_word(a: char, b: char) -> bool {
    let is = |c: char| (c.is_alphanumeric() || c == '_') && c < '\u{2e80}';
    is(a) && is(b)
}

/// Where in `text`, in characters.
pub fn matches(text: &str, wanted: &Wanted) -> Vec<Range<usize>> {
    let low = |c: char| match wanted.case {
        true => c,
        false => c.to_lowercase().next().unwrap_or(c),
    };
    let find: Vec<char> = wanted.find.chars().map(low).collect();
    let (Some(first), Some(last)) = (find.first(), find.last()) else {
        return Vec::new();
    };
    let text: Vec<char> = text.chars().map(low).collect();
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut at = 0;
    while at + find.len() <= text.len() {
        let end = at + find.len();
        let is_whole = || {
            let before = at.checked_sub(1).map(|i| text[i]);
            !before.is_some_and(|c| are_one_word(c, *first))
                && !text.get(end).is_some_and(|c| are_one_word(*last, *c))
        };
        if text[at..end] == find[..] && (!wanted.whole || is_whole()) {
            out.push(at..end);
            at = end;
        } else {
            at += 1;
        }
    }
    out
}

/// `text` with something else at these places, which are one after the other.
pub fn with(text: &TextDocument, all: &[TextReplacement]) -> TextDocument {
    let mut out = text.clone();
    // (From the end on: what is before it stays where it is.)
    for one in all.iter().rev() {
        out.replace_range(one.range.clone(), &one.text);
    }
    out
}

/// Where letters have a font, in characters.
pub fn with_font(text: &TextDocument, font: &str) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for (range, style) in styles(text) {
        match out.last_mut() {
            _ if style.font != font => {}
            Some(last) if last.end == range.start => last.end = range.end,
            _ => out.push(range),
        }
    }
    out
}

/// The styles of its letters one after the other. (An empty text has one all the same.)
pub fn styles(text: &TextDocument) -> impl Iterator<Item = (Range<usize>, &TextStyle)> {
    let count = text.text.chars().count();
    let runs = text.runs.iter().filter(move |r| r.start < count);
    let starts = std::iter::once((0, &text.style)).chain(runs.map(|r| (r.start, &r.style)));
    let ends = text
        .runs
        .iter()
        .map(|r| r.start)
        .filter(move |s| *s < count);
    starts
        .zip(ends.chain(std::iter::once(count)))
        .map(|((from, style), to)| (from..to, style))
}

/// Which marks get a typesetter's in their place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Marks {
    /// `ff`, `fi` and `ffi` as one letter.
    pub ligature_ff: bool,
    /// `ff`, `fl` and `ffl` as one letter.
    pub ligature_fl: bool,
    /// Straight quotes and apostrophes.
    pub quotes: bool,
    /// Several spaces after a period as one.
    pub spaces: bool,
    /// Two hyphens as an en dash, three as an em dash.
    pub dashes: bool,
    /// Three periods as one mark.
    pub ellipses: bool,
    /// `1/2` and others there is a letter for.
    pub fractions: bool,
}

const FRACTIONS: [(&str, &str); 9] = [
    ("1/2", "½"),
    ("1/4", "¼"),
    ("3/4", "¾"),
    ("1/3", "⅓"),
    ("2/3", "⅔"),
    ("1/8", "⅛"),
    ("3/8", "⅜"),
    ("5/8", "⅝"),
    ("7/8", "⅞"),
];

/// What of `text` becomes something else then, one after the other.
pub fn marks(text: &str, wanted: Marks) -> Vec<TextReplacement> {
    let text: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let before = at.checked_sub(1).map(|i| text[i]);
        let new = mark(&text[at..], before, wanted);
        let Some((count, new)) = new else {
            at += 1;
            continue;
        };
        out.push(TextReplacement {
            range: at..at + count,
            text: new.into(),
        });
        at += count;
    }
    out
}

/// What the beginning of `rest` becomes, and how many letters of it.
fn mark(rest: &[char], before: Option<char>, wanted: Marks) -> Option<(usize, &'static str)> {
    let is = |what: &str| {
        what.chars()
            .eq(rest.iter().copied().take(what.chars().count()))
    };
    let count = |c: char| rest.iter().take_while(|r| **r == c).count();
    let letter = |on: bool, was: &'static str, now: &'static str| {
        (on && is(was)).then_some((was.len(), now))
    };
    let some = wanted.ligature_ff || wanted.ligature_fl;
    match *rest.first()? {
        'f' => letter(wanted.ligature_ff, "ffi", "ﬃ")
            .or_else(|| letter(wanted.ligature_fl, "ffl", "ﬄ"))
            .or_else(|| letter(some, "ff", "ﬀ"))
            .or_else(|| letter(wanted.ligature_ff, "fi", "ﬁ"))
            .or_else(|| letter(wanted.ligature_fl, "fl", "ﬂ")),
        quote @ ('"' | '\'') if wanted.quotes => {
            let opens = before.is_none_or(|c| {
                c.is_whitespace() || matches!(c, '(' | '[' | '{' | '<' | '-' | '–' | '—' | '/')
                    // (One right after the other: `"'Yes,' they said."`)
                    || (matches!(c, '"' | '\'') && rest.get(1).is_some_and(|c| c.is_alphanumeric()))
            });
            let new = match (quote, opens) {
                ('"', true) => "“",
                ('"', false) => "”",
                (_, true) => "‘",
                (_, false) => "’",
            };
            Some((1, new))
        }
        ' ' if wanted.spaces && before == Some('.') && count(' ') > 1 => Some((count(' '), " ")),
        '-' if wanted.dashes && before != Some('-') => match count('-') {
            2 => Some((2, "–")),
            3 => Some((3, "—")),
            _ => None,
        },
        '.' if wanted.ellipses && before != Some('.') && count('.') == 3 => Some((3, "…")),
        '1'..='9' if wanted.fractions => {
            let part = |c: char| c.is_alphanumeric() || matches!(c, '/' | '.' | ',');
            let all = FRACTIONS.iter().filter(|(was, _)| is(was));
            let mut whole = all.filter(|(was, _)| {
                !before.is_some_and(part)
                    && !rest.get(was.len()).is_some_and(|c| {
                        // (A period ends the sentence.)
                        c.is_alphanumeric() || *c == '/'
                    })
            });
            whole.next().map(|(was, now)| (was.len(), *now))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_found_in_words_and_alone() {
        let find = |text: &str, find: &str, case: bool, whole: bool| {
            let find = find.to_owned();
            matches(text, &Wanted { find, case, whole })
        };
        assert_eq!(find("The other one", "the", false, false), [0..3, 5..8]);
        assert_eq!(find("The other one", "the", true, false), [5..8]);
        assert_eq!(find("The other one", "the", false, true), [0..3]);
        assert_eq!(find("aaaa", "aa", false, false), [0..2, 2..4]);
        assert_eq!(find("今天天气好", "天气", false, true), [2..4]);
        assert_eq!(find("Ünï", "ÜNÏ", false, false), [0..3]);
        assert!(find("all", "", false, false).is_empty());
        assert!(find("al", "all", false, false).is_empty());
    }

    #[test]
    fn letters_in_place_of_others_keep_their_styles() {
        let mut text = TextDocument::new("red green red", "Arial", 12.0);
        text.edit_styles(4..9, |s| s.font = "Courier".into());
        text.edit_styles(10..13, |s| s.font_size = 20.0);
        let new = |range: Range<usize>| TextReplacement {
            range,
            text: "yellow".into(),
        };
        let now = with(&text, &[new(0..3), new(10..13)]);
        assert_eq!(now.text, "yellow green yellow");
        assert_eq!(with_font(&now, "Courier"), [7..12]);
        assert_eq!(with_font(&now, "Arial"), [0..7, 12..19]);
        let sizes: Vec<_> = styles(&now).map(|(at, s)| (at, s.font_size)).collect();
        assert_eq!(
            sizes,
            [(0..7, 12.0), (7..12, 12.0), (12..13, 12.0), (13..19, 20.0)]
        );
    }

    #[test]
    fn marks_are_those_of_a_typesetter() {
        let all = Marks {
            ligature_ff: true,
            ligature_fl: true,
            quotes: true,
            spaces: true,
            dashes: true,
            ellipses: true,
            fractions: true,
        };
        let done = |text: &str, wanted: Marks| {
            let doc = TextDocument::new(text, "Arial", 12.0);
            with(&doc, &marks(text, wanted)).text
        };
        for (was, now) in [
            ("\"It's 'fine',\" they said", "“It’s ‘ﬁne’,” they said"),
            ("\"'Yes'\"", "“‘Yes’”"),
            ("office, offline, off", "oﬃce, oﬄine, oﬀ"),
            ("End.   Next  one", "End. Next  one"),
            ("1--2 and so---on ----", "1–2 and so—on ----"),
            ("Well... ....", "Well… ...."),
            (
                "1/2 and 11/2, 1/25, 1/2/26, 3/4.",
                "½ and 11/2, 1/25, 1/2/26, ¾.",
            ),
        ] {
            assert_eq!(done(was, all), now);
            assert_eq!(done(was, Marks::default()), was);
        }
        let only = Marks {
            ligature_fl: true,
            ..Marks::default()
        };
        assert_eq!(done("fi fl ff ffi", only), "fi ﬂ ﬀ ﬀi");
    }
}
