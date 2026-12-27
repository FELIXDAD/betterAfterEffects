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
    AutoKern, BaselineDirection, BaselineOption, BoxAlign, DigitSet, FirstBaseline,
    LineOrientation, ParagraphStyle, StyleRun, TextBox, TextDocument, TextJoin, TextStyle,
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
    /// [`Cos::at`], keys only.
    fn at_mut(&mut self, path: &[&str]) -> Option<&mut Cos<'a>> {
        path.iter().try_fold(self, |v, step| match v {
            Cos::Dict(d) => d.iter_mut().find(|(k, _)| k == step).map(|(_, v)| v),
            _ => None,
        })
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

/// `btdk` with a run of paragraph style for each paragraph, as AE has them:
/// it takes a longer one, as BAE wrote until 0.2.0, for a single paragraph,
/// whose text is on one line. `None`: they are so.
pub(crate) fn with_paragraphs(btdk: &[u8]) -> Option<Vec<u8>> {
    let parser = |at| Parser {
        data: btdk,
        at,
        entries: Vec::new(),
        items: Vec::new(),
    };
    // Where the value of `key` of the dictionary at `at` starts; 0: all of it.
    let entry = |at: usize, key: &str| {
        let mut p = parser(at);
        if p.peek(b"<<") {
            p.at += 2;
        }
        loop {
            p.space();
            let found = p.key()? == key;
            p.space();
            if found {
                return Some(p.at);
            }
            p.value(0)?;
        }
    };
    // Where each value of the array at `at` is.
    let values = |at: usize| {
        let mut p = parser(at);
        let mut out = Vec::new();
        p.at += p.peek(b"[").then_some(1)?;
        loop {
            p.space();
            if p.peek(b"]") {
                return Some(out);
            }
            let from = p.at;
            p.value(0)?;
            out.push(from..p.at);
        }
    };
    let path = |at: usize, keys: &[&str]| keys.iter().try_fold(at, |at, key| entry(at, key));
    let mut out = Vec::with_capacity(btdk.len());
    let mut done = 0;
    for doc in values(path(0, &["1", "1"])?)? {
        let text = parser(path(doc.start, &["0", "0"])?).value(0)?;
        let mut paragraphs = text
            .text()?
            .split_inclusive('\r')
            .map(|p| p.encode_utf16().count())
            .collect::<std::collections::VecDeque<_>>();
        for run in values(path(doc.start, &["0", "5", "0"])?)? {
            let length = entry(run.start, "1")?;
            let mut p = parser(length);
            let Some(Cos::Number(n)) = p.value(0) else {
                return None;
            };
            let (mut n, length) = (n as usize, length..p.at);
            let mut lengths = Vec::new();
            while n > 0 {
                let left = paragraphs.front_mut()?;
                let part = n.min(*left);
                lengths.push(part);
                n -= part;
                *left -= part;
                if *left == 0 {
                    paragraphs.pop_front();
                }
            }
            if lengths.len() > 1 {
                out.extend_from_slice(&btdk[done..run.start]);
                for (i, n) in lengths.into_iter().enumerate() {
                    if i > 0 {
                        out.push(b' ');
                    }
                    out.extend_from_slice(&btdk[run.start..length.start]);
                    out.extend_from_slice(n.to_string().as_bytes());
                    out.extend_from_slice(&btdk[length.end..run.end]);
                }
                done = run.end;
            }
        }
    }
    if done == 0 {
        return None;
    }
    out.extend_from_slice(&btdk[done..]);
    // An even length stays one: what follows starts at one.
    if out.len() % 2 != btdk.len() % 2 {
        out.push(b' ');
    }
    Some(out)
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
    let root = parse(btdk).ok_or("text engine data");
    let read = root.and_then(|root| current_documents(&root, &plain_inks));
    read.or_else(|e| {
        legacy_documents(btdk)
            .map(|docs| (docs, Vec::new()))
            .ok_or(e)
    })
}

/// AE's text engine data with numbered keys (AE CS6 on).
fn current_documents(
    root: &Cos<'_>,
    inks: Inks<'_>,
) -> Result<(Vec<TextDocument>, Vec<&'static str>), &'static str> {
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
        let char_runs = runs(doc, "6", "6", &char_sheets, text, |s| {
            char_style(s, &fonts, inks)
        });
        let para_runs = runs(doc, "5", "5", &para_sheets, text, paragraph_style);
        let (Some(first), Some(first_para)) = (char_runs.first(), para_runs.first()) else {
            return Err("style runs");
        };
        let mut d = TextDocument::new(text, "", 0.0);
        d.style = first.style.clone();
        d.paragraph = first_para.style.clone();
        d.runs = changes(&char_runs);
        d.paragraphs = changes(&para_runs);
        kerning(doc, &mut d);
        let frame = doc
            .at(&["1", "0", "[0]", "0"])
            .and_then(Cos::number)
            .and_then(|i| frames.get(i as usize));
        if let Some(f) = frame {
            match f.at(&["0", "2", "1"]).and_then(Cos::number) {
                None | Some(0.0) => {}
                Some(2.0) => d.line_orientation = LineOrientation::Vertical,
                Some(1.0) => {
                    d.line_orientation = LineOrientation::Vertical;
                    d.columns_left_to_right = true;
                }
                Some(_) => notes.push("line orientation"),
            }
            d.text_box = text_box(f);
            // A height that follows the text stays with a text that is not
            // changed: AE 26.2.1 quits where it has to fit the box to a text
            // as it reads it.
            if f.at(&["0", "2", "14"]).and_then(Cos::number).unwrap_or(0.0) != 0.0 {
                notes.push("text box height that fits the text");
            }
            if f.at(&["0", "2", "0"]).and_then(Cos::number) == Some(1.0) {
                let points: Vec<f64> = f
                    .at(&["0", "1", "0"])
                    .map_or(&[][..], Cos::array)
                    .iter()
                    .filter_map(Cos::number)
                    .collect();
                set_box(&mut d, &points);
            }
        }
        out.push(d);
    }
    if out.is_empty() {
        return Err("no text document");
    }
    Ok((out, notes))
}

/// The colour of a grey (one number) or of inks (four).
type Inks<'a> = &'a dyn Fn(&[f64]) -> Option<[f64; 3]>;

fn plain_inks(inks: &[f64]) -> Option<[f64; 3]> {
    match *inks {
        [grey] => Some([grey; 3]),
        [c, m, y, k] => Some(plain_cmyk([c, m, y, k])),
        _ => None,
    }
}

/// Inks without a profile.
fn plain_cmyk([c, m, y, k]: [f64; 4]) -> [f64; 3] {
    [c, m, y].map(|v| (1.0 - v) * (1.0 - k))
}

/// A text of an Illustrator document: Illustrator keeps all its texts in the same engine data
/// AE keeps one layer's in.
#[derive(Clone, Debug)]
pub struct IllustratorText {
    /// Its box, if any, around the box's middle.
    pub document: TextDocument,
    /// Where the start of its first line (the middle of its box) is, y down, in the engine's
    /// coordinates: the document's from its ruler's origin.
    pub position: [f64; 2],
    /// The axes of the text's own space.
    pub axes: [[f64; 2]; 2],
    /// Text on a path; its start is then no matter.
    pub on_path: Option<TextOnPath>,
    /// The cubic curves of the shape it is in, in the text's own space; none: there is no other
    /// than its box.
    pub shape: Vec<[f64; 8]>,
    /// What of it is not in the document.
    pub unread: Vec<Unread>,
}

/// Settings of a text of Illustrator that [`illustrator_texts`] sees, but does not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unread {
    /// Its box has columns or rows.
    Columns,
    /// Its box is no upright rectangle.
    Shape,
    /// Letters turned by themselves.
    Turned,
    /// Underlined or struck through.
    Lines,
    Tabs,
    /// Bullets or numbers.
    List,
    /// OpenType features beside the usual ligatures; proportional metrics.
    Features,
    /// The weight, width … of a variable font.
    Axes,
    /// Filled or stroked with a pattern.
    Pattern,
}

/// The path a text of Illustrator runs along, in the engine's coordinates.
#[derive(Clone, Debug)]
pub struct TextOnPath {
    /// Its cubic curves: start, both handles, end.
    pub curves: Vec<[f64; 8]>,
    /// Where the text begins and ends: the number of the curve, and how far along it.
    pub range: [f64; 2],
    /// It runs the other way, on the other side.
    pub flipped: bool,
}

/// The texts in `data`, by the number an object of the document has for its text; `inks` is the
/// colour of a grey (one number) or of four inks, `is_pattern` says whether a paint of this name
/// is a pattern: such a one is black here. `Err` for one: what about it is not read.
pub fn illustrator_texts(
    data: &[u8],
    inks: &dyn Fn(&[f64]) -> Option<[f64; 3]>,
    is_pattern: &dyn Fn(&str) -> bool,
) -> Option<Vec<Result<IllustratorText, &'static str>>> {
    let mut root = parse(data)?;
    name_fonts_on_axes(&mut root);
    let stories = match &mut root {
        Cos::Dict(entries) => match &mut entries.iter_mut().find(|(k, _)| k == "1")?.1 {
            Cos::Dict(d) => match &mut d.iter_mut().find(|(k, _)| k == "1")?.1 {
                Cos::Array(stories) => std::mem::take(stories),
                _ => return None,
            },
            _ => return None,
        },
        _ => return None,
    };
    let frames: Vec<Cos<'_>> = (root.at(&["0", "8", "0"]).map_or(&[][..], Cos::array)).to_vec();
    let read = |s| read_story(&mut root, &frames, s, inks, is_pattern);
    Some(stories.into_iter().map(read).collect())
}

/// Between the name of a variable font and where it is on its axes: these are in the font's
/// order, and only the font itself says which they are.
const ON_AXES: char = '\u{1}';

/// Gives the fonts that have a place on their axes a name that says so.
fn name_fonts_on_axes(root: &mut Cos<'_>) {
    let Some(Cos::Array(fonts)) = root.at_mut(&["0", "1", "0"]) else {
        return;
    };
    for font in fonts {
        let Some(font) = font.at_mut(&["0", "0"]) else {
            continue;
        };
        let axes = font.at(&["4"]).map_or(&[][..], Cos::array);
        // (16.16.)
        let axes = axes.iter().filter_map(|v| Some(v.number()? / 65536.0));
        let axes: Vec<String> = axes.map(|v| v.to_string()).collect();
        if let Some(Cos::Text(name)) = font.at_mut(&["0"]).filter(|_| !axes.is_empty()) {
            name.push(ON_AXES);
            name.push_str(&axes.join(","));
        }
    }
}

/// The name of a font of [`illustrator_texts`] and the values of its axes in the font's order,
/// where it has a place on these: `None` for any other font.
pub fn font_on_axes(name: &str) -> Option<(&str, Vec<f32>)> {
    let (font, axes) = name.split_once(ON_AXES)?;
    Some((
        font,
        axes.split(',').filter_map(|v| v.parse().ok()).collect(),
    ))
}

fn read_story<'a>(
    root: &mut Cos<'a>,
    frames: &[Cos<'a>],
    story: Cos<'a>,
    inks: Inks<'_>,
    is_pattern: &dyn Fn(&str) -> bool,
) -> Result<IllustratorText, &'static str> {
    let known_paint = |story: &Cos<'_>| {
        let runs = story.at(&["0", "6", "0"]).map_or(&[][..], Cos::array);
        let paints = runs.iter().flat_map(|r| {
            let style = r.at(&["0", "0", "6"]);
            ["53", "54"].map(|k| style.and_then(|s| s.at(&[k])))
        });
        paints.flatten().all(|p| {
            let color = p.at(&["0", "1"]).map_or(&[][..], Cos::array);
            matches!(color.len(), 2 | 4 | 5)
        })
    };
    if story.at(&["1", "0"]).map_or(&[][..], Cos::array).len() != 1 {
        return Err("text that goes on in another frame");
    }
    let at = story.at(&["1", "0", "[0]", "0"]).and_then(Cos::number);
    let frame = at.and_then(|i| frames.get(i as usize)).ok_or("a text")?;
    let numbers = |path: &[&str]| -> Vec<f64> {
        let all = frame.at(path).map_or(&[][..], Cos::array);
        all.iter().filter_map(Cos::number).collect()
    };
    let on_path = match frame.at(&["0", "2", "0"]).and_then(Cos::number) {
        Some(2.0) => {
            let points = numbers(&["0", "1", "0"]);
            let curves = points.as_chunks::<8>().0.to_vec();
            let end = curves.len() as f64;
            Some(TextOnPath {
                curves,
                range: numbers(&["0", "2", "6"])[..]
                    .try_into()
                    .unwrap_or([0.0, end]),
                flipped: matches!(frame.at(&["0", "2", "11", "6"]), Some(Cos::Bool(true))),
            })
        }
        _ => None,
    };
    if on_path.as_ref().is_some_and(|p| p.curves.is_empty()) {
        return Err("text on a path");
    }
    if !known_paint(&story) {
        return Err("text with a pattern or a gradient");
    }
    let mut unread = unread(root, &story, frame);
    if has_pattern(&story, is_pattern) {
        unread.push(Unread::Pattern);
    }
    // The documents are read one by one: one that is not read leaves the others.
    put_story(root, story);
    let (mut documents, _) = current_documents(root, inks).map_err(|_| "a text")?;
    let mut document = documents.pop().ok_or("a text")?;
    let start = match (document.box_position, document.box_size) {
        (Some([x, y]), Some([w, h])) => {
            document.box_position = Some([-w / 2.0, -h / 2.0]);
            [x + w / 2.0, y + h / 2.0]
        }
        _ if let Some(path) = &on_path => [path.curves[0][0], path.curves[0][1]],
        _ => match numbers(&["0", "0"])[..] {
            [x, y] => [x, y],
            // (The origin is not said.)
            [] => [0.0; 2],
            _ => return Err("a text"),
        },
    };
    let shape = match unread.contains(&Unread::Shape) {
        true => numbers(&["0", "1", "0"]),
        false => Vec::new(),
    };
    let shape = shape.as_chunks::<8>().0.iter();
    let shape = shape.map(|c| std::array::from_fn(|i| c[i] - start[i % 2]));
    let shape = shape.collect();
    let m = numbers(&["0", "2", "2"]);
    let [a, b, c, d, x, y] = m[..].try_into().unwrap_or([1., 0., 0., 1., 0., 0.]);
    Ok(IllustratorText {
        document,
        position: [
            a * start[0] + c * start[1] + x,
            b * start[0] + d * start[1] + y,
        ],
        axes: [[a, b], [c, d]],
        on_path,
        shape,
        unread,
    })
}

/// Whether letters of `story` are painted with a pattern. Only its name says so: the colour
/// beside that is black.
fn has_pattern(story: &Cos<'_>, is_pattern: &dyn Fn(&str) -> bool) -> bool {
    let runs = story.at(&["0", "6", "0"]).map_or(&[][..], Cos::array);
    let paints = runs.iter().filter_map(|r| r.at(&["0", "0", "6"]));
    let mut paints = paints.flat_map(|s| ["53", "54"].map(|k| s.at(&[k])));
    paints.any(|paint| {
        let Some(paint) = paint else { return false };
        let color = paint.at(&["0", "1"]).map_or(&[][..], Cos::array);
        let black = matches!(color, [_, grey] if grey.number() == Some(0.0));
        black && paint.at(&["5"]).and_then(Cos::text).is_some_and(is_pattern)
    })
}

/// What `story` in `frame` has that is not read, by the engine's numbers for the settings.
fn unread(root: &Cos<'_>, story: &Cos<'_>, frame: &Cos<'_>) -> Vec<Unread> {
    /// The glyphs' height in the line, discretionary and alternate ligatures, old style,
    /// fractions, ordinals, swash, titling, stylistic alternates, ornaments, the figures' kind,
    /// proportional metrics, kana, italics, Japanese forms.
    const FEATURES: [&str; 15] = [
        "14", "19", "21", "22", "23", "24", "25", "26", "28", "29", "30", "31", "32", "33", "39",
    ];
    let set = |v: Option<&Cos<'_>>| match v {
        Some(Cos::Bool(on)) => *on,
        Some(v) => v.number().is_some_and(|n| n != 0.0),
        None => false,
    };
    let mut out = Vec::new();
    let mut found = |what: Unread, is: bool| {
        if is && !out.contains(&what) {
            out.push(what);
        }
    };
    let count = |key: &str| frame.at(&["0", "2", key]).and_then(Cos::number);
    let more = |key: &str| count(key).is_some_and(|n| n > 1.0);
    found(Unread::Columns, more("3") || more("4"));
    if count("0") == Some(1.0) {
        let points = frame.at(&["0", "1", "0"]).map_or(&[][..], Cos::array);
        let points: Vec<f64> = points.iter().filter_map(Cos::number).collect();
        let points = points.as_chunks::<2>().0;
        let ends = |axis: usize| {
            let all = points.iter().map(|p| p[axis]);
            let ends = all.fold([f64::MAX, f64::MIN], |[a, b], v| [a.min(v), b.max(v)]);
            move |p: &[f64; 2]| ends.iter().any(|e| (e - p[axis]).abs() < 0.01)
        };
        let (x, y) = (ends(0), ends(1));
        found(Unread::Shape, !points.iter().all(|p| x(p) && y(p)));
    }
    if let Some(Cos::Text(text)) = story.at(&["0", "0"]) {
        found(Unread::Tabs, text.contains('\t'));
    }
    let runs = |list: &str| story.at(&["0", list, "0"]).map_or(&[][..], Cos::array);
    // A run that says nothing of a setting has its character style's, or the document's.
    let sheet = root.at(&["1", "2"]);
    let named = runs("6").iter().filter_map(|r| {
        let at = format!("[{}]", r.at(&["0", "0", "5"])?.number()? as usize);
        root.at(&["0", "5", "0", &at, "0", "6"])
    });
    let styles: Vec<&Cos<'_>> = (runs("6").iter())
        .filter_map(|r| r.at(&["0", "0", "6"]))
        .collect();
    for s in styles.iter().copied().chain(sheet).chain(named) {
        found(Unread::Turned, set(s.at(&["10"])));
        found(Unread::Lines, set(s.at(&["15"])) || set(s.at(&["16"])));
        let feature = FEATURES.iter().any(|k| set(s.at(&[k])));
        found(Unread::Features, feature);
    }
    let font = |s: &Cos<'_>| s.at(&["0"]).and_then(Cos::number);
    let common = sheet.and_then(font);
    let mut fonts: Vec<f64> = styles.iter().filter_map(|s| font(s).or(common)).collect();
    if styles.is_empty() {
        fonts.extend(common);
    }
    let listed = |r: &Cos<'_>| {
        let of = |key: &str| r.at(&["0", "0", "5", key]);
        ["36", "48"]
            .iter()
            .any(|k| matches!(of(k), Some(Cos::Number(_) | Cos::Dict(_))))
    };
    found(Unread::List, runs("5").iter().any(listed));
    let set_up = |i: &f64| {
        let at = format!("[{}]", *i as usize);
        let axes = root.at(&["0", "1", "0", &at, "0", "0", "4"]);
        axes.is_some_and(|a| !a.array().is_empty())
    };
    found(Unread::Axes, fonts.iter().any(set_up));
    out
}

/// Makes `story` the only one of `root`.
fn put_story<'a>(root: &mut Cos<'a>, story: Cos<'a>) {
    if let Cos::Dict(entries) = root
        && let Some((_, Cos::Dict(d))) = entries.iter_mut().find(|(k, _)| k == "1")
        && let Some((_, stories)) = d.iter_mut().find(|(k, _)| k == "1")
    {
        *stories = Cos::Array(vec![story]);
    }
}

/// The settings of a frame's box, by the engine's numbers.
const BOX_ALIGNS: [BoxAlign; 4] = [
    BoxAlign::Top,
    BoxAlign::Center,
    BoxAlign::Bottom,
    BoxAlign::Justify,
];
const FIRST_BASELINES: [FirstBaseline; 9] = [
    FirstBaseline::Minimum,
    FirstBaseline::Ascent,
    FirstBaseline::CapHeight,
    FirstBaseline::Leading,
    FirstBaseline::XHeight,
    FirstBaseline::EmBox,
    FirstBaseline::Legacy,
    FirstBaseline::MinimumAsian,
    FirstBaseline::TypoAscent,
];
/// The digits by the engine's numbers; 2 are the Hindi ones.
const DIGIT_SETS: [DigitSet; 5] = [
    DigitSet::Default,
    DigitSet::Arabic,
    DigitSet::Default,
    DigitSet::Farsi,
    DigitSet::ArabicRtl,
];

fn numbered<T: Copy + Default>(all: &[T], number: Option<f64>) -> T {
    let at = number.map(|n| n as usize);
    at.and_then(|i| all.get(i)).copied().unwrap_or_default()
}

/// The number of `v` in `all`.
fn number_of<T: PartialEq>(all: &[T], v: &T) -> usize {
    all.iter().position(|x| x == v).unwrap_or(0)
}

/// The engine's numbers of a box's vertical alignment and first baseline.
pub(crate) fn box_numbers(b: &TextBox) -> [usize; 2] {
    [
        number_of(&BOX_ALIGNS, &b.align),
        number_of(&FIRST_BASELINES, &b.first_baseline),
    ]
}

/// The engine's number of a character's digits.
pub(crate) fn digits_number(s: &TextStyle) -> usize {
    match s.hindi_digits {
        true => 2,
        false => number_of(&DIGIT_SETS, &s.digit_set),
    }
}

fn text_box(frame: &Cos<'_>) -> TextBox {
    let number = |path: &[&str]| {
        frame
            .at(&[&["0", "2"], path].concat())
            .and_then(Cos::number)
    };
    TextBox {
        inset: number(&["9"]).unwrap_or(0.0),
        align: numbered(&BOX_ALIGNS, number(&["13"])),
        // None: the ascender, AE's own.
        first_baseline: match number(&["10", "0"]) {
            None => FirstBaseline::default(),
            n => numbered(&FIRST_BASELINES, n),
        },
        first_baseline_min: number(&["10", "1"]).unwrap_or(0.0),
    }
}

/// Kerning set by hand: before the first character (`7`) and, by runs of
/// characters, after each (`8`).
fn kerning(doc: &Cos<'_>, d: &mut TextDocument) {
    d.first_kerning = doc.at(&["0", "7"]).and_then(Cos::number).unwrap_or(0.0);
    let array = doc.at(&["0", "8", "0"]).map_or(&[][..], Cos::array);
    let runs = array.iter().map(|run| {
        let by = run.at(&["0", "0"]).and_then(Cos::number).unwrap_or(0.0);
        let length = run.at(&["1"]).and_then(Cos::number).unwrap_or(0.0);
        (length as usize, by)
    });
    let runs = placed(runs, &d.text);
    let count = d.text.chars().count();
    for (i, run) in runs.iter().enumerate() {
        let end = runs.get(i + 1).map_or(count, |next| next.start);
        if run.style != 0.0 && run.start < end {
            d.edit_styles(run.start..end, |s| s.kerning = run.style);
        }
    }
}

/// Paragraph text in the box around `points` (x, y, x, y …).
fn set_box(d: &mut TextDocument, points: &[f64]) {
    let (xs, ys): (Vec<f64>, Vec<f64>) = points
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| (p[0], p[1]))
        .unzip();
    let min = |v: &[f64]| v.iter().copied().fold(f64::INFINITY, f64::min);
    let max = |v: &[f64]| v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if !xs.is_empty() {
        d.box_size = Some([max(&xs) - min(&xs), max(&ys) - min(&ys)]);
        d.box_position = Some([min(&xs), min(&ys)]);
    }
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
    let array = doc.at(&["0", list, "0"]).map_or(&[][..], Cos::array);
    // Illustrator leaves out what is all the default style.
    if array.is_empty() {
        let sheet = sheets.first().copied();
        let all = sheet.map(|_| (text.len() + 1, style(&Lookup { own: None, sheet })));
        return placed(all.into_iter(), text);
    }
    let runs = array.iter().map(|run| {
        let lookup = Lookup {
            own: run.at(&["0", "0", style_key]),
            sheet: run
                .at(&["0", "0", if style_key == "6" { "5" } else { "6" }])
                .and_then(Cos::number)
                .and_then(|i| sheets.get(i as usize).copied()),
        };
        let len = run.at(&["1"]).and_then(Cos::number).unwrap_or(0.0) as usize;
        (len, style(&lookup))
    });
    placed(runs, text)
}

/// Runs of these lengths (UTF-16 units) with their starts in characters.
fn placed<T>(runs: impl Iterator<Item = (usize, T)>, text: &str) -> Vec<StyleRun<T>> {
    let units: Vec<usize> = text.chars().map(char::len_utf16).collect();
    let mut out = Vec::new();
    let (mut unit, mut index) = (0usize, 0usize);
    for (len, style) in runs {
        // The run of the final `\r` starts past the text.
        if index < units.len() || out.is_empty() {
            out.push(StyleRun {
                start: index,
                style,
            });
        }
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

fn char_style(l: &Lookup<'_>, fonts: &[&str], inks: Inks<'_>) -> TextStyle {
    let num = |k: &str| l.number(k);
    let flag = |k: &str| l.flag(k).unwrap_or(false);
    // Colors: `<< /99 /SimplePaint /0 << /1 [ a r g b ] >> >>`; Illustrator's are grey or
    // CMYK as well.
    let paint = |k: &str| -> Option<[f64; 4]> {
        let c: Vec<f64> = l
            .get(k)?
            .at(&["0", "1"])?
            .array()
            .iter()
            .filter_map(Cos::number)
            .collect();
        let ([r, g, b], a) = match c[..] {
            [a, r, g, b] => ([r, g, b], a),
            [a, ref rest @ ..] => (inks(rest)?, a),
            [] => return None,
        };
        Some([r, g, b, a])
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
    s.auto_kern = match num("11") {
        Some(0.0) => AutoKern::None,
        Some(2.0) => AutoKern::Optical,
        _ => AutoKern::Metrics,
    };
    s.ligatures = flag("18");
    s.no_break = flag("52");
    s.hindi_digits = num("70") == Some(2.0);
    s.digit_set = numbered(&DIGIT_SETS, num("70"));
    s.tsume = num("36").map_or(0.0, |v| v * 100.0);
    match num("12") {
        Some(1.0) => s.small_caps = true,
        // All Small Caps (3) look like All Caps: AE makes only lower case
        // letters smaller.
        Some(2.0 | 3.0) => {
            s.all_caps = true;
            s.all_small_caps = num("12") == Some(3.0);
        }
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
    // 2, AE's own default, lays Latin letters on their side.
    s.baseline_direction = baseline_direction(num("35"));
    s.stroke_width = num("63").unwrap_or(0.0);
    s.stroke_over_fill = flag("58");
    s.line_join = match num("62") {
        Some(1.0) => TextJoin::Round,
        Some(2.0) => TextJoin::Bevel,
        _ => TextJoin::Miter,
    };
    s
}

/// AE's `BaselineDirection` as the text engine numbers it.
fn baseline_direction(number: Option<f64>) -> BaselineDirection {
    match number {
        Some(1.0) => BaselineDirection::UprightRoman,
        Some(3.0) => BaselineDirection::TateChuYoko,
        _ => BaselineDirection::Default,
    }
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
        top_leading: num("8") == 1.0,
        hanging_punctuation: l.flag("21") == Some(true),
        every_line: l.flag("29") == Some(true),
        no_hyphens: l.flag("9") == Some(false),
        right_to_left: num("33") == 1.0,
    }
}

/// The text engine data AE's older presets keep: the same with named keys
/// (`DocumentObjects ▸ TextObjects`, one per Source Text key).
fn legacy_documents(btdk: &[u8]) -> Option<Vec<TextDocument>> {
    use effectcraft_psd::engine_data::{self, EValue};
    // Its keys are not wrapped in a dictionary.
    let engine = engine_data::parse(&[b"<<", btdk, b">>"].concat());
    let array = |v: Option<&EValue>| -> Vec<EValue> {
        match v {
            Some(EValue::Array(a)) => a.clone(),
            _ => Vec::new(),
        }
    };
    let font = |features: &EValue| -> Option<String> {
        let i = features.get("Font")?.num()?;
        let at = format!("DocumentResources/FontSet/Resources/{i}/Resource/Identifier/Name");
        match engine.path(&at)? {
            EValue::Str(name) => Some(name.clone()),
            _ => None,
        }
    };
    let document = |object: &EValue| -> Option<TextDocument> {
        let model = object.get("Model")?;
        let Some(EValue::Str(raw)) = model.get("Text") else {
            return None;
        };
        let text = raw.strip_suffix('\r').unwrap_or(raw);
        let runs = |list: &str, features: &str| -> Vec<(usize, EValue)> {
            array(model.path(&format!("{list}/RunArray")))
                .iter()
                .filter_map(|run| {
                    let length = run.get("Length").and_then(EValue::num).unwrap_or_default();
                    let features = run.path(&format!("RunData/{features}/Features"))?;
                    Some((length as usize, features.clone()))
                })
                .collect()
        };
        let chars = runs("StyleRun", "StyleSheet");
        let chars = chars.iter().map(|(n, f)| {
            let mut style = named_char_style(f);
            style.font = font(f).unwrap_or_default();
            (*n, style)
        });
        let chars = placed(chars, text);
        let paragraphs = runs("ParagraphRun", "ParagraphSheet");
        let paragraphs = paragraphs.iter().map(|(n, f)| (*n, named_paragraph(f)));
        let paragraphs = placed(paragraphs, text);
        let mut d = TextDocument::new(text, "", 0.0);
        d.style = chars.first()?.style.clone();
        d.runs = changes(&chars);
        if let Some(first) = paragraphs.first() {
            d.paragraph = first.style.clone();
            d.paragraphs = changes(&paragraphs);
        }
        let frame = object.path("View/Frames/0/Resource").and_then(EValue::num);
        let frame = frame.and_then(|i| {
            engine.path(&format!(
                "DocumentResources/TextFrameSet/Resources/{i}/Resource"
            ))
        });
        if let Some(frame) = frame {
            if frame.path("Data/LineOrientation").and_then(EValue::num) == Some(2.0) {
                d.line_orientation = LineOrientation::Vertical;
            }
            if frame.path("Data/Type").and_then(EValue::num) == Some(1.0) {
                let points = array(frame.path("Bezier/Points"));
                let points: Vec<f64> = points.iter().filter_map(EValue::num).collect();
                set_box(&mut d, &points);
            }
        }
        Some(d)
    };
    array(engine.path("DocumentObjects/TextObjects"))
        .iter()
        .map(document)
        .collect::<Option<Vec<_>>>()
        .filter(|docs| !docs.is_empty())
}

/// [`char_style`] with named keys (without the font).
fn named_char_style(features: &effectcraft_psd::engine_data::EValue) -> TextStyle {
    use effectcraft_psd::engine_data::EValue;
    let num = |k: &str| features.get(k).and_then(EValue::num);
    let flag = |k: &str| match features.get(k) {
        Some(EValue::Bool(b)) => Some(*b),
        _ => None,
    };
    let on = |k: &str| flag(k) == Some(true);
    let paint = |k: &str| -> Option<[f64; 4]> {
        match features.path(&format!("{k}/Color/Values"))? {
            EValue::Array(argb) => {
                let c: Vec<f64> = argb.iter().filter_map(EValue::num).collect();
                (c.len() == 4).then(|| [c[1], c[2], c[3], c[0]])
            }
            _ => None,
        }
    };
    let mut s = TextDocument::new("", "", 0.0).style;
    s.font_size = num("FontSize").unwrap_or_default();
    s.faux_bold = on("FauxBold");
    s.faux_italic = on("FauxItalic");
    if !on("AutoLeading") {
        s.leading = num("Leading");
    }
    s.horizontal_scale = num("HorizontalScale").map_or(100.0, |v| v * 100.0);
    s.vertical_scale = num("VerticalScale").map_or(100.0, |v| v * 100.0);
    s.tracking = num("Tracking").unwrap_or_default();
    s.baseline_shift = num("BaselineShift").unwrap_or_default();
    s.tsume = num("Tsume").map_or(0.0, |v| v * 100.0);
    s.small_caps = num("FontCaps") == Some(1.0);
    s.all_caps = num("FontCaps") == Some(2.0);
    s.baseline_option = match num("FontBaseline") {
        Some(1.0) => BaselineOption::Superscript,
        Some(2.0) => BaselineOption::Subscript,
        _ => BaselineOption::Normal,
    };
    if let Some(c) = paint("FillColor") {
        s.fill_color = c;
    }
    if flag("FillFlag") == Some(false) {
        s.fill_color[3] = 0.0;
    }
    let stroke = paint("StrokeColor");
    if on("StrokeFlag") {
        s.stroke_color = stroke;
    } else {
        s.stroke_off_color = stroke.filter(|c| *c != [0.0, 0.0, 0.0, 1.0]);
    }
    s.baseline_direction = baseline_direction(num("BaselineDirection"));
    s.stroke_width = num("LineWidth").unwrap_or_default();
    s.stroke_over_fill = on("FillFirst");
    s.line_join = match num("LineJoin") {
        Some(1.0) => TextJoin::Round,
        Some(2.0) => TextJoin::Bevel,
        _ => TextJoin::Miter,
    };
    s
}

/// [`paragraph_style`] with named keys.
fn named_paragraph(features: &effectcraft_psd::engine_data::EValue) -> ParagraphStyle {
    let num = |k: &str| {
        let v = features.get(k);
        v.and_then(effectcraft_psd::engine_data::EValue::num)
            .unwrap_or_default()
    };
    ParagraphStyle {
        justification: JUSTIFICATIONS
            .get(num("Justification") as usize)
            .copied()
            .unwrap_or("left")
            .to_owned(),
        first_line_indent: num("FirstLineIndent"),
        left_indent: num("StartIndent"),
        right_indent: num("EndIndent"),
        space_before: num("SpaceBefore"),
        space_after: num("SpaceAfter"),
        ..ParagraphStyle::default()
    }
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

    /// Text as presets of AE before CS6 keep it, keys by name: every run's
    /// style, the paragraphs' and the text box.
    #[test]
    fn older_text_keeps_its_runs_and_its_box() {
        let utf16 = |t: &str| -> Vec<u8> {
            let units = std::iter::once(0xfeff).chain(t.encode_utf16());
            let bytes = units.flat_map(u16::to_be_bytes);
            // `(`, `)` and `\` inside a string are escaped.
            bytes
                .flat_map(|b| match b {
                    b'(' | b')' | b'\\' => vec![b'\\', b],
                    _ => vec![b],
                })
                .collect()
        };
        let style = |font: u8, size: f64, more: &str| {
            format!(
                "/RunData << /StyleSheet << /Features << /Font {font} /FontSize {size} \
                 /AutoLeading true /FillFirst true /LineWidth 3.0 /FillColor << /Color << \
                 /Values [ 1.0 0.5 0.25 0.0 ] >> >> {more} >> >> >>"
            )
        };
        let mut data = b"/DocumentResources << /FontSet << /Resources [".to_vec();
        for name in ["ArialMT", "Georgia"] {
            data.extend(b"<< /Resource << /Identifier << /Name (");
            data.extend(utf16(name));
            data.extend(b") >> >> >>");
        }
        data.extend(
            b"] >> /TextFrameSet << /Resources [ << /Resource << /Bezier << /Points [ \
              -10.0 -20.0 90.0 -20.0 90.0 30.0 -10.0 30.0 ] >> /Data << /Type 1 \
              /LineOrientation 0 >> >> >> ] >> >> /DocumentObjects << /TextObjects [ << \
              /Model << /Text (",
        );
        data.extend(utf16("ab\rcd\r"));
        data.extend(
            format!(
                ") /ParagraphRun << /RunArray [ << /RunData << /ParagraphSheet << /Features << \
                 /Justification 2 >> >> >> /Length 3 >> << /RunData << /ParagraphSheet << \
                 /Features << /Justification 1 /SpaceBefore 4.0 >> >> >> /Length 3 >> ] >> \
                 /StyleRun << /RunArray [ << {} /Length 1 >> << {} /Length 5 >> ] >> >> \
                 /View << /Frames [ << /Resource 0 >> ] >> >> ] >>",
                style(0, 40.0, "/Tracking 25"),
                style(
                    1,
                    20.0,
                    "/HorizontalScale 1.5 /StrokeFlag true /StrokeColor << /Color << \
                     /Values [ 1.0 0.0 0.0 1.0 ] >> >>"
                ),
            )
            .bytes(),
        );
        let (docs, notes) = documents(&data).unwrap();
        assert!(notes.is_empty());
        let [d] = docs.as_slice() else {
            panic!("{docs:?}")
        };
        assert_eq!(d.text, "ab\rcd");
        assert_eq!(
            (d.style.font.as_str(), d.style.font_size),
            ("ArialMT", 40.0)
        );
        assert_eq!(d.style.fill_color, [0.5, 0.25, 0.0, 1.0]);
        assert_eq!((d.style.tracking, d.style.leading), (25.0, None));
        assert_eq!(
            (d.style.stroke_width, d.style.stroke_over_fill),
            (3.0, true)
        );
        let [run] = d.runs.as_slice() else {
            panic!("{d:?}")
        };
        assert_eq!((run.start, run.style.font.as_str()), (1, "Georgia"));
        assert_eq!(run.style.horizontal_scale, 150.0);
        assert_eq!(run.style.stroke_color, Some([0.0, 0.0, 1.0, 1.0]));
        assert_eq!(d.paragraph.justification, "center");
        assert_eq!(d.paragraphs[0].start, 3);
        assert_eq!(d.paragraphs[0].style.justification, "right");
        assert_eq!(d.paragraphs[0].style.space_before, 4.0);
        assert_eq!(d.box_size, Some([100.0, 50.0]));
        assert_eq!(d.box_position, Some([-10.0, -20.0]));
    }
}
