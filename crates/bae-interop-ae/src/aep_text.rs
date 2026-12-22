//! Text documents in `.aep` files (the Source Text property's `btdk`).
//!
//! AE keeps them as Adobe text engine data: a PostScript-like dictionary
//! (`<< /0 … >>`, `[ … ]`, `(UTF-16 strings)`, `/Names`, numbers, booleans)
//! whose keys are numbers. What the numbers mean was worked out against AE
//! 26.2.1 by changing one setting at a time (`tests/aep/build_t6.jsx`):
//!
//! - `/0` resources: `/1/0` fonts (`/0/0/0` PostScript name), `/5/0` and
//!   `/6/0` character and paragraph style sheets, `/8/0` text frames (`/0/1/0`
//!   the box outline, `/0/2/0` 1 for box text, `/0/2/1` 2 for vertical text).
//! - `/1/1` one document per Source Text key: `/0/0` the text (with a final
//!   `\r`), `/0/5/0` paragraph runs and `/0/6/0` character runs (`/0/0/5` or
//!   `/0/0/6` the style, `/1` the length in UTF-16 units), `/1/0/0/0` the frame.

use std::borrow::Cow;

use bae_model::{
    BaselineOption, LineOrientation, ParagraphStyle, StyleRun, TextDocument, TextJoin, TextStyle,
};

/// One engine data value. Keys and names borrow from the data.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Cos<'a> {
    Dict(Vec<(Cow<'a, str>, Cos<'a>)>),
    Array(Vec<Cos<'a>>),
    Text(String),
    Bytes(Vec<u8>),
    Name(Cow<'a, str>),
    Number(f64),
    Bool(bool),
}

impl<'a> Cos<'a> {
    /// The value at a path of dictionary keys (`"3"`) and array indices
    /// (`"[2]"`).
    pub(crate) fn at(&self, path: &[&str]) -> Option<&Cos<'a>> {
        let mut v = self;
        for step in path {
            v = match (v, step.strip_prefix('[').and_then(|s| s.strip_suffix(']'))) {
                (Cos::Array(a), Some(i)) => a.get(i.parse::<usize>().ok()?)?,
                (Cos::Dict(d), None) => &d.iter().find(|(k, _)| k == step)?.1,
                _ => return None,
            };
        }
        Some(v)
    }
    fn number(&self) -> Option<f64> {
        match self {
            Cos::Number(n) => Some(*n),
            _ => None,
        }
    }
    fn bool(&self) -> Option<bool> {
        match self {
            Cos::Bool(b) => Some(*b),
            _ => None,
        }
    }
    fn text(&self) -> Option<&str> {
        match self {
            Cos::Text(t) => Some(t),
            _ => None,
        }
    }
    fn array(&self) -> &[Cos<'a>] {
        match self {
            Cos::Array(a) => a,
            _ => &[],
        }
    }
}

/// Deeper than any document AE writes; bounds the recursion on bad input.
const MAX_DEPTH: usize = 128;

/// Parses engine data (the top level is a dictionary without brackets).
pub(crate) fn parse(data: &[u8]) -> Option<Cos<'_>> {
    let mut p = Parser {
        data,
        at: 0,
        entries: Vec::new(),
        items: Vec::new(),
    };
    loop {
        p.space();
        if p.at >= data.len() {
            return Some(Cos::Dict(p.entries));
        }
        let key = p.key()?;
        let value = p.value(0)?;
        p.entries.push((key, value));
    }
}

/// The bytes that end a token.
const DELIMITERS: [bool; 256] = {
    let mut table = [false; 256];
    let delimiters = b" \t\r\n\0/<>[]()";
    let mut i = 0;
    while i < delimiters.len() {
        table[delimiters[i] as usize] = true;
        i += 1;
    }
    table
};

struct Parser<'a> {
    data: &'a [u8],
    at: usize,
    /// The entries and items of the dictionaries and arrays being read, each
    /// moved into a vector of its own size when it closes.
    entries: Vec<(Cow<'a, str>, Cos<'a>)>,
    items: Vec<Cos<'a>>,
}

impl<'a> Parser<'a> {
    fn space(&mut self) {
        while self
            .data
            .get(self.at)
            .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n' | 0))
        {
            self.at += 1;
        }
    }
    fn peek(&self, s: &[u8]) -> bool {
        self.data.get(self.at..self.at + s.len()) == Some(s)
    }
    /// A run of characters up to a delimiter.
    fn token(&mut self) -> &'a [u8] {
        let start = self.at;
        while self
            .data
            .get(self.at)
            .is_some_and(|&b| !DELIMITERS[b as usize])
        {
            self.at += 1;
        }
        &self.data[start..self.at]
    }
    fn key(&mut self) -> Option<Cow<'a, str>> {
        if !self.peek(b"/") {
            return None;
        }
        self.at += 1;
        Some(String::from_utf8_lossy(self.token()))
    }
    fn value(&mut self, depth: usize) -> Option<Cos<'a>> {
        if depth > MAX_DEPTH {
            return None;
        }
        self.space();
        if self.peek(b"<<") {
            self.at += 2;
            let mark = self.entries.len();
            loop {
                self.space();
                if self.peek(b">>") {
                    self.at += 2;
                    return Some(Cos::Dict(self.entries.split_off(mark)));
                }
                let key = self.key()?;
                let value = self.value(depth + 1)?;
                self.entries.push((key, value));
            }
        }
        match *self.data.get(self.at)? {
            b'[' => {
                self.at += 1;
                let mark = self.items.len();
                loop {
                    self.space();
                    if self.peek(b"]") {
                        self.at += 1;
                        return Some(Cos::Array(self.items.split_off(mark)));
                    }
                    let item = self.value(depth + 1)?;
                    self.items.push(item);
                }
            }
            b'(' => {
                // Bytes up to `)`; a backslash keeps the next byte as is.
                self.at += 1;
                let mut bytes = Vec::new();
                loop {
                    match *self.data.get(self.at)? {
                        b')' => break,
                        b'\\' => {
                            bytes.push(*self.data.get(self.at + 1)?);
                            self.at += 2;
                        }
                        b => {
                            bytes.push(b);
                            self.at += 1;
                        }
                    }
                }
                self.at += 1;
                Some(match bytes.strip_prefix(&[0xFE, 0xFF]) {
                    Some(utf16) => Cos::Text(String::from_utf16_lossy(
                        &utf16
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|c| u16::from_be_bytes(*c))
                            .collect::<Vec<_>>(),
                    )),
                    None => Cos::Bytes(bytes),
                })
            }
            b'/' => Some(Cos::Name(self.key()?)),
            _ => {
                let t = self.token();
                match t {
                    b"true" => Some(Cos::Bool(true)),
                    b"false" => Some(Cos::Bool(false)),
                    _ => std::str::from_utf8(t)
                        .ok()?
                        .parse::<f64>()
                        .ok()
                        .map(Cos::Number),
                }
            }
        }
    }
}

const JUSTIFICATIONS: &[&str] = &[
    "left",
    "right",
    "center",
    "justify_last_left",
    "justify_last_right",
    "justify_last_center",
    "justify_all",
];

/// The documents in a `btdk` (one per Source Text key), and what could not be
/// read in them.
pub(crate) fn documents(
    btdk: &[u8],
) -> Result<(Vec<TextDocument>, Vec<&'static str>), &'static str> {
    current_documents(btdk).or_else(|e| {
        legacy_documents(btdk)
            .map(|docs| (docs, Vec::new()))
            .ok_or(e)
    })
}

/// AE's text engine data with numbered keys (AE CS6 on).
fn current_documents(btdk: &[u8]) -> Result<(Vec<TextDocument>, Vec<&'static str>), &'static str> {
    let root = parse(btdk).ok_or("text engine data")?;
    let fonts: Vec<&str> = root
        .at(&["0", "1", "0"])
        .map_or(&[][..], Cos::array)
        .iter()
        .map(|f| f.at(&["0", "0", "0"]).and_then(Cos::text).unwrap_or(""))
        .collect();
    let sheets = |at: &str, style: &str| -> Vec<&Cos<'_>> {
        root.at(&["0", at, "0"])
            .map_or(&[][..], Cos::array)
            .iter()
            .filter_map(|s| s.at(&["0", style]))
            .collect()
    };
    let char_sheets = sheets("5", "6");
    let para_sheets = sheets("6", "5");
    let frames = root.at(&["0", "8", "0"]).map_or(&[][..], Cos::array);
    let mut notes = Vec::new();
    let mut out = Vec::new();
    for doc in root.at(&["1", "1"]).map_or(&[][..], Cos::array) {
        let raw = doc.at(&["0", "0"]).and_then(Cos::text).ok_or("text")?;
        let text = raw.strip_suffix('\r').unwrap_or(raw);
        // Character runs: the style, else its style sheet's value.
        let char_runs = runs(doc, "6", "6", &char_sheets, text, |s| char_style(s, &fonts));
        let para_runs = runs(doc, "5", "5", &para_sheets, text, paragraph_style);
        let (Some(first), Some(first_para)) = (char_runs.first(), para_runs.first()) else {
            return Err("style runs");
        };
        let mut d = TextDocument::new(text, "", 0.0);
        d.style = first.style.clone();
        d.paragraph = first_para.style.clone();
        d.runs = changes(&char_runs);
        d.paragraphs = changes(&para_runs);
        let frame = doc
            .at(&["1", "0", "[0]", "0"])
            .and_then(Cos::number)
            .and_then(|i| frames.get(i as usize));
        if let Some(f) = frame {
            match f.at(&["0", "2", "1"]).and_then(Cos::number) {
                None | Some(0.0) => {}
                Some(2.0) => d.line_orientation = LineOrientation::Vertical,
                Some(_) => notes.push("line orientation"),
            }
            if f.at(&["0", "2", "0"]).and_then(Cos::number) == Some(1.0) {
                let pts: Vec<f64> = f
                    .at(&["0", "1", "0"])
                    .map_or(&[][..], Cos::array)
                    .iter()
                    .filter_map(Cos::number)
                    .collect();
                let (xs, ys): (Vec<f64>, Vec<f64>) =
                    pts.as_chunks::<2>().0.iter().map(|p| (p[0], p[1])).unzip();
                let min = |v: &[f64]| v.iter().copied().fold(f64::INFINITY, f64::min);
                let max = |v: &[f64]| v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                if !xs.is_empty() {
                    d.box_size = Some([max(&xs) - min(&xs), max(&ys) - min(&ys)]);
                    d.box_position = Some([min(&xs), min(&ys)]);
                }
            }
        }
        out.push(d);
    }
    if out.is_empty() {
        return Err("no text document");
    }
    Ok((out, notes))
}

/// A run's style: its own value for a key, else its style sheet's.
struct Lookup<'a> {
    own: Option<&'a Cos<'a>>,
    sheet: Option<&'a Cos<'a>>,
}

impl<'a> Lookup<'a> {
    fn get(&self, key: &str) -> Option<&'a Cos<'a>> {
        self.own
            .and_then(|s| s.at(&[key]))
            .or_else(|| self.sheet.and_then(|s| s.at(&[key])))
    }
    fn number(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(Cos::number)
    }
    fn flag(&self, key: &str) -> Option<bool> {
        self.get(key).and_then(Cos::bool)
    }
}

/// A document's runs (`/0/<list>/0`), each style looked up in the run, then
/// in its style sheet; starts in characters (AE counts UTF-16 units).
fn runs<'a, T>(
    doc: &'a Cos<'a>,
    list: &str,
    style_key: &str,
    sheets: &[&'a Cos<'a>],
    text: &str,
    style: impl Fn(&Lookup<'a>) -> T,
) -> Vec<StyleRun<T>> {
    let units: Vec<usize> = text.chars().map(char::len_utf16).collect();
    let mut out = Vec::new();
    let (mut unit, mut index) = (0usize, 0usize);
    for run in doc.at(&["0", list, "0"]).map_or(&[][..], Cos::array) {
        let lookup = Lookup {
            own: run.at(&["0", "0", style_key]),
            sheet: run
                .at(&["0", "0", if style_key == "6" { "5" } else { "6" }])
                .and_then(Cos::number)
                .and_then(|i| sheets.get(i as usize).copied()),
        };
        // The run of the final `\r` starts past the text.
        if index < units.len() || out.is_empty() {
            out.push(StyleRun {
                start: index,
                style: style(&lookup),
            });
        }
        let len = run.at(&["1"]).and_then(Cos::number).unwrap_or(0.0) as usize;
        let end = unit + len;
        while unit < end && index < units.len() {
            unit += units[index];
            index += 1;
        }
        unit = unit.max(end);
    }
    out
}

/// The runs after the first that change the style.
fn changes<T: Clone + PartialEq>(runs: &[StyleRun<T>]) -> Vec<StyleRun<T>> {
    let mut out: Vec<StyleRun<T>> = Vec::new();
    for pair in runs.windows(2) {
        let prev = out.last().map_or(&pair[0].style, |r| &r.style);
        if pair[1].style != *prev && pair[1].start > 0 {
            out.push(pair[1].clone());
        }
    }
    out
}

fn char_style(l: &Lookup<'_>, fonts: &[&str]) -> TextStyle {
    let num = |k: &str| l.number(k);
    let flag = |k: &str| l.flag(k).unwrap_or(false);
    // Colors: `<< /99 /SimplePaint /0 << /1 [ a r g b ] >> >>`.
    let paint = |k: &str| -> Option<[f64; 4]> {
        let c: Vec<f64> = l
            .get(k)?
            .at(&["0", "1"])?
            .array()
            .iter()
            .filter_map(Cos::number)
            .collect();
        (c.len() == 4).then(|| [c[1], c[2], c[3], c[0]])
    };
    let mut s = TextDocument::new("", "", 0.0).style;
    s.font = num("0")
        .and_then(|i| fonts.get(i as usize))
        .map_or_else(String::new, |f| (*f).to_owned());
    s.font_size = num("1").unwrap_or(0.0);
    s.faux_bold = flag("2");
    s.faux_italic = flag("3");
    s.leading = (!l.flag("4").unwrap_or(true)).then(|| num("5")).flatten();
    // Fractions in the file, percent in BAE.
    s.horizontal_scale = num("6").map_or(100.0, |v| v * 100.0);
    s.vertical_scale = num("7").map_or(100.0, |v| v * 100.0);
    s.tracking = num("8").unwrap_or(0.0);
    s.baseline_shift = num("9").unwrap_or(0.0);
    match num("12") {
        Some(1.0) => s.small_caps = true,
        Some(2.0) => s.all_caps = true,
        _ => {}
    }
    s.baseline_option = match num("13") {
        Some(1.0) => BaselineOption::Superscript,
        Some(2.0) => BaselineOption::Subscript,
        _ => BaselineOption::Normal,
    };
    if let Some(c) = paint("53") {
        s.fill_color = c;
    }
    // Without fill (applyFill off) the color stays, transparent (BAE's way).
    if l.flag("56") == Some(false) {
        s.fill_color[3] = 0.0;
    }
    match (flag("57"), paint("54")) {
        (true, color) => s.stroke_color = color,
        // Black is what a stroke that never was on has.
        (false, color) => s.stroke_off_color = color.filter(|c| *c != [0.0, 0.0, 0.0, 1.0]),
    }
    s.stroke_width = num("63").unwrap_or(0.0);
    s.stroke_over_fill = flag("58");
    s.line_join = match num("62") {
        Some(1.0) => TextJoin::Round,
        Some(2.0) => TextJoin::Bevel,
        _ => TextJoin::Miter,
    };
    s
}

fn paragraph_style(l: &Lookup<'_>) -> ParagraphStyle {
    let num = |k: &str| l.number(k).unwrap_or(0.0);
    ParagraphStyle {
        justification: JUSTIFICATIONS
            .get(num("0") as usize)
            .copied()
            .unwrap_or("left")
            .to_owned(),
        first_line_indent: num("1"),
        left_indent: num("2"),
        right_indent: num("3"),
        space_before: num("4"),
        space_after: num("5"),
        ..ParagraphStyle::default()
    }
}

/// The text engine data AE's older presets keep (named keys:
/// `DocumentObjects ▸ TextObjects`, one per Source Text key): each text
/// with its first style.
fn legacy_documents(btdk: &[u8]) -> Option<Vec<TextDocument>> {
    use effectcraft_psd::engine_data::{self, EValue};
    // Its keys are not wrapped in a dictionary.
    let engine = engine_data::parse(&[b"<<", btdk, b">>"].concat());
    let Some(EValue::Array(objects)) = engine.path("DocumentObjects/TextObjects") else {
        return None;
    };
    let document = |object: &EValue| -> Option<TextDocument> {
        let model = object.get("Model")?;
        let Some(EValue::Str(raw)) = model.get("Text") else {
            return None;
        };
        let features = model.path("StyleRun/RunArray/0/RunData/StyleSheet/Features")?;
        let num = |k: &str| features.get(k).and_then(EValue::num);
        let flag = |k: &str| features.get(k) == Some(&EValue::Bool(true));
        let font = num("Font").and_then(|i| {
            let at = format!("DocumentResources/FontSet/Resources/{i}/Resource/Identifier/Name");
            match engine.path(&at)? {
                EValue::Str(name) => Some(name.clone()),
                _ => None,
            }
        })?;
        let text = raw.strip_suffix('\r').unwrap_or(raw);
        let mut d = TextDocument::new(text, font, num("FontSize")?);
        if let Some(EValue::Array(argb)) = features.path("FillColor/Color/Values")
            && let [_, r, g, b] = argb.as_slice()
        {
            d.style.fill_color = [r.num()?, g.num()?, b.num()?, 1.0];
        }
        d.style.tracking = num("Tracking").unwrap_or_default();
        if !flag("AutoLeading") {
            d.style.leading = num("Leading");
        }
        d.style.faux_bold = flag("FauxBold");
        d.style.faux_italic = flag("FauxItalic");
        let justification = model
            .path("ParagraphRun/RunArray/0/RunData/ParagraphSheet/Features/Justification")
            .and_then(EValue::num);
        d.paragraph.justification = match justification {
            Some(1.0) => "right",
            Some(2.0) => "center",
            _ => "left",
        }
        .into();
        Some(d)
    };
    objects.iter().map(document).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_data_parses_with_escapes_and_bounds() {
        let v = parse(b" /0 << /1 [ 1 -2.5 .5 true /nil (\xfe\xff\x00a\\)\x00\x00b) ] >>").unwrap();
        assert_eq!(v.at(&["0", "1", "[1]"]), Some(&Cos::Number(-2.5)));
        assert_eq!(v.at(&["0", "1", "[2]"]), Some(&Cos::Number(0.5)));
        // `\)` is the byte 0x29: U+2900 + 'b'.
        assert_eq!(
            v.at(&["0", "1", "[5]"]).and_then(Cos::text),
            Some("a\u{2900}b")
        );
        // Unclosed and too deep: an error, not a panic.
        assert!(parse(b"/0 << /1 [ 1 2").is_none());
        let deep = format!("/0 {}", "[ ".repeat(1000));
        assert!(parse(deep.as_bytes()).is_none());
    }
}
