//! Illustrator's own data cut into its objects, by the lines each is written in. Nothing is left
//! out: what nobody changed is written back as it was.
//!
//! An object is the lines from the end of the one before it: what changes of the colours and
//! line widths (the data only say what is another than before), its outline or `u … U`, then what
//! is said about it: a dictionary in comments with its name, and how it is seen (`Xy`, `XW`).
//!
//! Two things are there twice. What has a look from the Appearance panel is drawn first, then the
//! object itself follows in comments (`%_`) and the look's name. A plug-in's object (a blend, an
//! envelope) has what it is made of in comments first, then what it draws, then the plug-in's name
//! and data (`XP`).

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PartKind {
    Layer,
    Group,
    Clip,
    Compound,
    /// With `W` it is the clipping path of the clip group it is in, with `*` a guide.
    Path,
    Text,
    /// An embedded picture, with its pixels.
    Raster,
    /// A linked one.
    Placed,
    Symbol,
    Mesh,
    /// Its look is from the Appearance panel: `parts` is what that draws, `own` the object.
    Styled,
    /// `parts` is what it draws, `own` what it is made of.
    Plugin,
}

/// An object. All ranges are of the data.
#[derive(Clone, Debug)]
pub(crate) struct Part {
    pub kind: PartKind,
    /// All of it, up to where the next one begins.
    pub all: Range<usize>,
    /// Of what has things in it: from the first of them to the line that ends it.
    pub inside: Range<usize>,
    /// The lowest first.
    pub parts: Vec<Part>,
    pub own: Vec<Part>,
    /// What is said about it once it is drawn: from its dictionary on.
    pub about: Range<usize>,
    pub mask: Option<Box<MaskPart>>,
    /// Of an object with a look that is in comments: they do not say that it is one thing. (Its
    /// number is that of what it is made of.)
    pub paired: bool,
}

/// The opacity mask of an object, in its dictionary.
#[derive(Clone, Debug, Default)]
pub(crate) struct MaskPart {
    /// The lowest first; all of them in comments.
    pub parts: Vec<Part>,
    /// It is dark where nothing is drawn, else light.
    pub clipping: bool,
    pub inverted: bool,
    pub disabled: bool,
}

/// The data of a file.
#[derive(Debug)]
pub(crate) struct Parts {
    /// Up to the first layer.
    pub head: Range<usize>,
    /// The lowest first.
    pub layers: Vec<Part>,
    pub tail: Range<usize>,
}

/// Layers and groups in one another deeper than this are not read.
const MAX_DEPTH: usize = 200;

/// `None`: something in it is not as it should be. Nothing may be changed in such data.
pub(crate) fn cut(data: &[u8]) -> Option<Parts> {
    let mut lines = Lines::new(data, 0);
    // (Libraries of brushes, swatches and symbols have no layer at all.)
    let mut trailer = None;
    loop {
        match lines.peek() {
            Some(line) if line.text == b"%AI5_BeginLayer" => break,
            Some(line) => {
                if line.text == b"%%PageTrailer" {
                    trailer = trailer.or(Some(lines.at));
                }
                lines.next();
            }
            None => {
                lines.at = trailer?;
                break;
            }
        }
    }
    let head = 0..lines.at;
    let mut layers = Vec::new();
    while lines.peek().is_some_and(|l| l.text == b"%AI5_BeginLayer") {
        layers.push(lines.layer(0)?);
    }
    Some(Parts {
        head,
        layers,
        tail: lines.at..data.len(),
    })
}

/// A line without its end, and without the `%_` of a comment where that is looked past.
#[derive(Clone, Copy, Debug)]
struct Line<'d> {
    text: &'d [u8],
    /// Where the next one begins.
    next: usize,
}

#[derive(Clone)]
struct Lines<'d> {
    data: &'d [u8],
    at: usize,
    /// All that is read is in comments.
    commented: bool,
}

impl<'d> Lines<'d> {
    fn new(data: &'d [u8], at: usize) -> Self {
        Lines {
            data,
            at,
            commented: false,
        }
    }

    /// The next line; `None` at the end, and where comments have ended.
    fn peek(&self) -> Option<Line<'d>> {
        let line = self.raw(self.at)?;
        match self.commented {
            false => Some(line),
            true => line
                .text
                .strip_prefix(b"%_")
                .map(|text| Line { text, ..line }),
        }
    }

    fn raw(&self, at: usize) -> Option<Line<'d>> {
        let rest = self.data.get(at..).filter(|rest| !rest.is_empty())?;
        let end = rest.iter().position(|b| matches!(b, b'\r' | b'\n'));
        let end = end.unwrap_or(rest.len());
        let ends = match rest[end..] {
            [b'\r', b'\n', ..] => 2,
            [_, ..] => 1,
            [] => 0,
        };
        Some(Line {
            text: &rest[..end],
            next: at + end + ends,
        })
    }

    fn next(&mut self) -> Option<Line<'d>> {
        let line = self.peek()?;
        self.at = line.next;
        Some(line)
    }

    /// Past the line `what`.
    fn past(&mut self, what: &[u8]) -> Option<()> {
        while self.next()?.text != what {}
        Some(())
    }

    // ------------------------------------------------------------ what is about an object

    /// Whether a dictionary of the object before begins here.
    fn has_dictionary(&self) -> bool {
        let line = self.raw(self.at);
        line.is_some_and(|l| l.text == b"%_/ArtDictionary :")
    }

    /// Past one: up to the `;` that ends it, and the empty comment after that.
    fn dictionary(&mut self, mask: &mut Option<Box<MaskPart>>, objects: usize) -> Option<()> {
        let mut depth = 0;
        // The mask being read, and how deep that is.
        let mut reading: Option<(i32, MaskPart)> = None;
        loop {
            let line = self.raw(self.at)?;
            self.at = line.next;
            let text = line.text.strip_prefix(b"%_").unwrap_or(line.text);
            if let Some((_, mask)) = &mut reading {
                match text {
                    b"X=" => {
                        let mut drawn = Lines {
                            commented: true,
                            ..self.clone()
                        };
                        mask.parts = drawn.objects(b"X+", objects + 1)?;
                        drawn.next();
                        self.at = drawn.at;
                        continue;
                    }
                    b"1 /Bool (Clipping) ," => mask.clipping = true,
                    b"1 /Bool (Inverted) ," => mask.inverted = true,
                    b"1 /Bool (Disabled) ," => mask.disabled = true,
                    _ => {}
                }
            }
            depth += entered(text);
            if depth == 2 && text == b"/Mask :" {
                reading = Some((depth, MaskPart::default()));
            } else if let Some((_, read)) = reading.take_if(|(at, _)| depth < *at) {
                *mask = Some(Box::new(read));
            }
            if text.ends_with(b"/ASCII85Decode ,") {
                // (Any characters are in there.)
                while let line = self.raw(self.at)?
                    && {
                        self.at = line.next;
                        !line.text.ends_with(b"~>")
                    }
                {}
            }
            if depth <= 0 {
                break;
            }
        }
        if self.raw(self.at).is_some_and(|l| l.text == b"%_") {
            self.at = self.raw(self.at)?.next;
        }
        Some(())
    }

    /// Past all that is said about the object before; `whole`: also how it is seen as a whole.
    fn about(
        &mut self,
        whole: bool,
        depth: usize,
    ) -> Option<(Range<usize>, Option<Box<MaskPart>>)> {
        let from = self.at;
        let mut mask = None;
        while self.has_dictionary() {
            self.dictionary(&mut mask, depth)?;
        }
        if whole {
            // How it is seen as a whole ends with `XW`. (What has none is how the next one is.)
            let mut on = self.clone();
            while let Some(line) = on.next() {
                match operator(line.text) {
                    b"Xy" | b"Xd" => {}
                    // (What holds then is said among them, too.)
                    b"XR" | b"D" | b"O" | b"R" | b"J" | b"j" | b"w" | b"M" | b"d" => {}
                    // (The look of what is made of the one before it.)
                    b"XW" if self.commented && is_look(line.text) => break,
                    b"XW" => {
                        self.at = on.at;
                        break;
                    }
                    _ => break,
                }
            }
        }
        Some((from..self.at, mask))
    }

    // ------------------------------------------------------------ objects

    fn layer(&mut self, depth: usize) -> Option<Part> {
        let from = self.at;
        self.past(b"%AI5_BeginLayer")?;
        while matches!(operator(self.peek()?.text), b"Lb" | b"Ln" | b"AE") {
            self.next();
        }
        let (_, mask) = self.about(false, depth)?;
        // Whether it is locked and hidden, as its objects would say it.
        for own in [b"A".as_slice(), b"Xw"] {
            if operator(self.peek()?.text) == own {
                self.next();
            }
        }
        let start = self.at;
        let parts = self.objects(b"LB", depth)?;
        let mut end = self.at;
        // (What it is as a whole was taken for how the next object is.)
        let mut back = Lines::new(self.data, parts.last().map_or(start, |p| p.all.end));
        if back.about(true, depth).is_some() && back.at <= end {
            end = parts.last().map_or(start, |p| p.all.end);
        }
        self.past(b"LB")?;
        self.past(b"%AI5_EndLayer--")?;
        Some(Part {
            kind: PartKind::Layer,
            all: from..self.at,
            inside: start..end,
            parts,
            own: Vec::new(),
            about: end..self.at,
            mask,
            paired: false,
        })
    }

    /// The objects up to the line `end`, which is still to come.
    fn objects(&mut self, end: &[u8], depth: usize) -> Option<Vec<Part>> {
        if depth > MAX_DEPTH {
            return None;
        }
        let mut out: Vec<Part> = Vec::new();
        // What the next one but one is made of, a plug-in's object: where it began, and how many
        // were there before.
        let mut source: Option<(usize, Vec<Part>, usize)> = None;
        // Where the one being read begins, and whether its outline has.
        let mut from = self.at;
        loop {
            let Some(line) = self.peek() else {
                // (Comments end where they do.)
                return (self.commented && end.is_empty() && source.is_none()).then_some(out);
            };
            if line.text == end {
                return source.is_none().then_some(out);
            }
            let kind = match line.text {
                b"%AI5_BeginLayer" => {
                    out.push(self.layer(depth + 1)?);
                    from = self.at;
                    continue;
                }
                _ if !self.commented && line.text.starts_with(b"%_") => {
                    // (Its dictionaries are read with it.)
                    let mut comments = Lines {
                        commented: true,
                        ..self.clone()
                    };
                    let own = comments.objects(b"", depth + 1)?;
                    self.at = comments.at;
                    let own_end = self.at;
                    // (Illustrator CC says how the object is painted after it, in no comment.)
                    let mut on = self.clone();
                    while on.peek().is_some_and(|l| is_state(operator(l.text))) {
                        on.next();
                    }
                    let ends =
                        |l: Line<'_>| l.text.starts_with(b"1 (") && operator(l.text) == b"XW";
                    if !out.is_empty() && on.peek().is_some_and(ends) {
                        self.at = on.at;
                    }
                    if operator(self.peek()?.text) == b"XW" {
                        let drawn = out.pop()?;
                        self.next();
                        out.push(Part {
                            kind: PartKind::Styled,
                            all: drawn.all.start..self.at,
                            inside: drawn.all.clone(),
                            parts: vec![drawn],
                            own,
                            about: own_end..self.at,
                            mask: None,
                            paired: false,
                        });
                        from = self.at;
                    } else if source.is_none() {
                        source = Some((from, own, out.len()));
                        from = self.at;
                    } else {
                        return None;
                    }
                    continue;
                }
                // In comments what an effect draws and what it is of are two, one after the other.
                _ if self.commented && is_look(line.text) => {
                    let about = self.at;
                    self.next();
                    let drawn = out.len().checked_sub(2).map(|at| out[at].kind);
                    if matches!(drawn, Some(PartKind::Group | PartKind::Clip))
                        && let Some((made_of, drawn)) = out.pop().zip(out.pop())
                    {
                        out.push(Part {
                            kind: PartKind::Styled,
                            all: drawn.all.start..self.at,
                            inside: drawn.all.clone(),
                            parts: vec![drawn],
                            own: vec![made_of],
                            about: about..self.at,
                            mask: None,
                            paired: true,
                        });
                    }
                    from = self.at;
                    continue;
                }
                b"u" => PartKind::Group,
                b"q" => PartKind::Clip,
                b"*u" => PartKind::Compound,
                b"/AI11Text :" => PartKind::Text,
                b"/SymbolInstance :" => PartKind::Symbol,
                b"/Mesh X!" => PartKind::Mesh,
                b"%AI5_BeginRaster" => PartKind::Raster,
                b"%AI5_BeginPlace" => PartKind::Placed,
                _ if line.text.starts_with(b"%") => {
                    self.next();
                    continue;
                }
                _ => match operator(line.text) {
                    b"f" | b"F" | b"s" | b"S" | b"b" | b"B" | b"n" | b"N" | b"*" => PartKind::Path,
                    b"XP" => PartKind::Plugin,
                    _ => {
                        self.next();
                        continue;
                    }
                },
            };
            self.next();
            let start = self.at;
            let mut inside = start..start;
            let mut parts = Vec::new();
            let mut own = Vec::new();
            match kind {
                PartKind::Group | PartKind::Clip | PartKind::Compound => {
                    let end: &[u8] = match kind {
                        PartKind::Group => b"U",
                        PartKind::Clip => b"Q",
                        _ => b"*U",
                    };
                    parts = self.objects(end, depth + 1)?;
                    inside.end = self.at;
                    self.next();
                }
                PartKind::Text | PartKind::Symbol => {
                    let mut depth = 1;
                    while depth > 0 {
                        depth += entered(self.next()?.text);
                    }
                    if self.peek().is_some_and(|l| l.text.is_empty()) {
                        self.next();
                    }
                }
                PartKind::Mesh => self.past(b"/End X!")?,
                PartKind::Raster => {
                    self.raster()?;
                    // (A path without points.)
                    if self.peek()?.text == b"N" {
                        self.next();
                    }
                }
                PartKind::Placed => {
                    let end = find(self.data, self.at, b"%AI5_EndPlace")?;
                    self.at = self.raw(end)?.next;
                    if self.peek()?.text == b"N" {
                        self.next();
                    }
                }
                PartKind::Plugin => {
                    // Its data, in comments of hexadecimal digits.
                    while self.peek().is_some_and(|l| is_hexadecimal(l.text)) {
                        self.next();
                    }
                    let before = source.as_ref().map(|(_, _, before)| *before);
                    if before.is_none_or(|before| out.len() == before + 1) {
                        let drawn = out.pop()?;
                        from = drawn.all.start;
                        inside = drawn.all.clone();
                        parts.push(drawn);
                    }
                    if let Some((begun, made_of, before)) = source.take() {
                        if out.len() != before {
                            return None;
                        }
                        (from, own) = (begun, made_of);
                    }
                }
                // (A gradient ends after the path it fills.)
                _ => {
                    if self.peek().is_some_and(|l| operator(l.text) == b"BB") {
                        self.next();
                    }
                }
            }
            let whole = kind != PartKind::Path && kind != PartKind::Compound;
            let (about, mask) = self.about(whole, depth)?;
            out.push(Part {
                kind,
                all: from..self.at,
                inside,
                parts,
                own,
                about,
                mask,
                paired: false,
            });
            from = self.at;
        }
    }

    /// Past an embedded picture. Its pixels are any bytes at all: past them by their length.
    fn raster(&mut self) -> Option<()> {
        loop {
            let line = self.next()?.text;
            let line = line.strip_prefix(b"%%BeginData: ".as_slice());
            if let Some(length) = line {
                let length = std::str::from_utf8(length).ok()?.trim().parse::<usize>();
                // (The length counts a line end of two where there is one: look for the mark.)
                let past = self.at.checked_add(length.ok()?.saturating_sub(2))?;
                self.at = find(self.data, past, b"%%EndData")?;
                let end = find(self.data, self.at, b"%AI5_EndRaster")?;
                self.at = self.raw(end)?.next;
                return Some(());
            }
        }
    }
}

/// Whether a line that ends with this says how the next objects are painted.
fn is_state(operator: &[u8]) -> bool {
    let known: [&[u8]; 25] = [
        b"O", b"R", b"J", b"j", b"w", b"M", b"d", b"D", b"XR", b"Xy", b"Xd", b"g", b"G", b"k",
        b"K", b"x", b"X", b"Xa", b"XA", b"Xx", b"XX", b"Xk", b"XK", b"p", b"P",
    ];
    known.contains(&operator)
}

/// Whether it says the look of an object: `1 (name) XW`.
fn is_look(line: &[u8]) -> bool {
    line.starts_with(b"1 (") && line.ends_with(b") XW")
}

/// The last word of a line: what it does.
fn operator(line: &[u8]) -> &[u8] {
    match line.iter().rposition(|b| *b == b' ') {
        Some(at) => &line[at + 1..],
        None => line,
    }
}

/// How many dictionaries and lists begin in this line of one, less those that end.
pub(super) fn entered(line: &[u8]) -> i32 {
    let has = |what: &[u8]| line.windows(what.len()).any(|w| w == what);
    // (`/Dictionary : /NotRecorded ,` begins one, `/XMLUID : (a) ; (AI10_ArtUID) ,` is whole.)
    let begins = line.starts_with(b"/") && (line.ends_with(b" :") || has(b" : ") && !has(b" ; "));
    i32::from(begins) - i32::from(line.starts_with(b";"))
}

fn is_hexadecimal(line: &[u8]) -> bool {
    let digits = line.strip_prefix(b"%");
    digits.is_some_and(|d| !d.is_empty() && d.iter().all(u8::is_ascii_hexdigit))
}

pub(super) fn find(data: &[u8], from: usize, what: &[u8]) -> Option<usize> {
    let rest = data.get(from..)?;
    let mut at = 0;
    loop {
        at += rest[at..].iter().position(|b| *b == what[0])?;
        if rest[at..].starts_with(what) {
            return Some(from + at);
        }
        at += 1;
    }
}

/// The objects of the symbol `name`, the lowest first.
pub(crate) fn symbol(data: &[u8], name: &str) -> Option<Vec<Part>> {
    named(data, b"%AI14_BeginSymbol", b"%AI10_EndSymbol", name)
}

/// The artwork `name` of a brush, the lowest first.
pub(crate) fn brush(data: &[u8], name: &str) -> Option<Vec<Part>> {
    named(
        data,
        b"%AI8_BeginBrushPattern",
        b"%AI8_EndBrushPattern",
        name,
    )
}

/// The objects between two lines, after the one with their name.
fn named(data: &[u8], begin: &[u8], end: &[u8], name: &str) -> Option<Vec<Part>> {
    let mut at = 0;
    loop {
        at = find(data, at, begin)?;
        let mut lines = Lines::new(data, at);
        lines.next();
        at = lines.at;
        let own = String::from_utf8_lossy(lines.next()?.text);
        if super::quoted(&own).as_deref() == Some(name) {
            return lines.objects(end, 0);
        }
    }
}

/// The objects of the pattern `name`, the lowest first, and the piece of its page that is repeated:
/// left, bottom, right, top, y up.
pub(crate) fn pattern(data: &[u8], name: &str) -> Option<([f64; 4], Vec<Part>)> {
    let mut at = 0;
    loop {
        at = find(data, at, b"%AI3_BeginPattern: ")?;
        let mut lines = Lines::new(data, at);
        let own = String::from_utf8_lossy(&lines.next()?.text[19..]).into_owned();
        at = lines.at;
        if super::quoted(&own).as_deref() != Some(name) {
            continue;
        }
        let area = String::from_utf8_lossy(lines.next()?.text).into_owned();
        let area = super::look::list(area.rsplit_once(") ")?.1)?;
        lines.commented = true;
        return Some((area, lines.objects(b"", 0)?));
    }
}

#[cfg(test)]
mod tests;
