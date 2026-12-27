//! The places of texts in the text engine's data: all texts of a document are in one piece, in a
//! format of its own (`/0 << /1 [ 1.0 (…) ] >>`, keys that are numbers). Only the numbers that say
//! where a text is are written; all else stays byte for byte.
//!
//! Measured in Illustrator 30.4: a text follows the matrix of its frame (`/2` of the frame's `/2`),
//! one in a box or on a path also its outline in the object. Numbers have a point: `1 0 0 1` is
//! read as four whole numbers, and the text is gone.

use std::ops::Range;

use bae_interop_ae::{IllustratorText, illustrator_text_data};
use bae_model::TextDocument;
use bae_vector::kurbo::{Affine, Point};

use super::look::numbers;
use super::parts;

const BEGINS: &[u8] = b"/AI11TextDocument : /ASCII85Decode ,";
/// Of the texts that looks and effects have drawn, which nobody types in: the same again.
const DRAWN: &[u8] = b"/AI11UndoFreeTextDocument : /ASCII85Decode ,";
/// Characters of a line.
const LINE: usize = 100;

/// The texts of a document.
pub(super) struct Engine {
    data: Vec<u8>,
    /// What they come after in the file's data.
    what: &'static [u8],
    /// How lines end there.
    line_end: Vec<u8>,
    /// Where the engine has the origin of the document's ruler.
    ruler: [f64; 2],
    changed: bool,
}

enum Step {
    Key(u32),
    Item(usize),
}
use Step::{Item, Key};

impl Engine {
    pub fn read(file: &[u8]) -> Option<Self> {
        Self::read_from(file, BEGINS, None)
    }

    /// Those that `self` belongs to have drawn. (The ruler is said once.)
    pub fn read_drawn(&self, file: &[u8]) -> Option<Self> {
        Self::read_from(file, DRAWN, Some(self.ruler))
    }

    fn read_from(file: &[u8], what: &'static [u8], ruler: Option<[f64; 2]>) -> Option<Self> {
        let (
            Range {
                start: from,
                end: to,
            },
            line_end,
        ) = packed_in(file, what)?;
        let packed: Vec<u8> = (file[from..to].split(|b| matches!(b, b'\r' | b'\n')))
            .flat_map(|line| line.strip_prefix(b"%").unwrap_or(line))
            .copied()
            .collect();
        let said = || {
            let after = String::from_utf8_lossy(&file[to..file.len().min(to + 200)]).into_owned();
            let mut lines = after.split(['\r', '\n']);
            let mut ruler = numbers(lines.find_map(|l| l.strip_suffix(" /RulerOrigin ,"))?);
            Some([ruler.next()?, ruler.next()?])
        };
        let ruler = ruler.or_else(said)?;
        Some(Engine {
            data: crate::pdf::file::ascii85(&packed).ok()?,
            what,
            line_end: line_end.to_vec(),
            ruler,
            changed: false,
        })
    }

    /// Where in the data the way of keys and numbers leads.
    fn find(&self, way: &[Step]) -> Option<Range<usize>> {
        find(&self.data, way)
    }

    /// Where the frame of a text says how it lies. `None`: the text goes on in another one, or it
    /// is not there.
    fn frame(&self, story: usize) -> Option<Range<usize>> {
        self.in_frame(story, 2)
    }

    /// What the frame of a text has as `key`: 1 its outline, 2 how it lies.
    fn in_frame(&self, story: usize, key: u32) -> Option<Range<usize>> {
        let of = |last| {
            [
                Key(1),
                Key(1),
                Item(story),
                Key(1),
                Key(0),
                Item(last),
                Key(0),
            ]
        };
        if self.find(&of(1)).is_some() {
            return None;
        }
        let number = std::str::from_utf8(&self.data[self.find(&of(0))?]);
        let frame: usize = number.ok()?.trim().parse().ok()?;
        self.find(&[Key(0), Key(8), Key(0), Item(frame), Key(0), Key(key)])
    }

    /// Whether [`Engine::place`] can.
    pub fn knows(&self, story: usize) -> bool {
        self.frame(story).is_some()
    }

    /// Does `by` to a text, in the drawing, where coordinates go down.
    pub fn place(&mut self, story: usize, by: Affine) -> Option<()> {
        let frame = self.frame(story)?;
        let (at, was) = matrix(&self.data[frame.clone()])?;
        let ruler = Affine::translate((self.ruler[0], self.ruler[1]));
        let now = ruler * by * ruler.inverse() * was;
        let all = now.as_coeffs().map(|v| format!("{v:.6}")).join(" ");
        let space = if at.is_empty() { " " } else { "" };
        let new = format!("/2 [ {all} ]{space}");
        let at = frame.start + at.start..frame.start + at.end;
        self.data.splice(at, new.into_bytes());
        self.changed = true;
        Some(())
    }

    /// The box a text is in, or what it runs along, is `curves` now, in the drawing: start, both
    /// handles, end. `closed`: it comes back to where it begins.
    pub fn shape(&mut self, story: usize, curves: &[[Point; 4]], closed: bool) -> Option<()> {
        let frame = self.frame(story)?;
        let (_, lies) = matrix(&self.data[frame.clone()])?;
        let to = lies.inverse() * Affine::translate((self.ruler[0], self.ruler[1]));
        if !to.is_finite() {
            return None;
        }
        let own = self.in_frame(story, 1)?;
        let list = find_in(&self.data[own.clone()], &[Key(0)])?;
        let list = own.start + list.start..own.start + list.end;
        let points = curves.iter().flatten().map(|p| to * *p);
        let points: String = points.map(|p| format!("{:.6} {:.6} ", p.x, p.y)).collect();
        // (Where the text begins and ends on them: the number of the curve, and how far.)
        let long = curves.len() as f64 - if closed { 0.01 } else { 0.0 };
        if let Some(range) = find_in(&self.data[frame.clone()], &[Key(6)]) {
            let count = items(&self.data, list.clone())?.len() / 8;
            if count != curves.len() {
                let range = frame.start + range.start..frame.start + range.end;
                let new = format!("[ 0.0 {long:.6} ]").into_bytes();
                // (What the frame says comes after its outline.)
                self.data.splice(range, new);
            }
        }
        self.data.splice(list, format!("[ {points}]").into_bytes());
        self.changed = true;
        Some(())
    }

    /// The text with the number `story` says `now`, where it said `was`. Letters that look as some
    /// did keep all that is said of those, also what is not read. (How it was laid out goes: that
    /// is done again.) `None`: it is not known.
    pub fn say(
        &mut self,
        story: usize,
        was: &TextDocument,
        now: &IllustratorText,
        cmyk: bool,
    ) -> Option<()> {
        self.frame(story)?;
        let own = [Key(1), Key(1), Item(story)];
        let old = self.find(&own)?;
        let old = Story::of(self.data[old].to_vec())?;
        let mut new = self.taken_in(now, cmyk)?;
        // The runs of both, by the letters they are of.
        let same = |of: usize, ends: &[usize], is: &dyn Fn(usize) -> bool| {
            let mut from = 0;
            for (i, end) in ends.iter().enumerate() {
                // (A run is one style; the last return is nobody's.)
                if from < of && is(from) {
                    return Some(i);
                }
                from = *end;
            }
            None
        };
        let letters = [was, &now.document].map(|d| Letters::of(&d.text));
        for kind in [LETTERS, PARAGRAPHS] {
            let ends = old.ends(kind);
            let count = letters[0].len();
            let mut from = 0;
            for (i, end) in new.ends(kind).into_iter().enumerate() {
                let at = letters[1].at(from);
                from = end;
                let is = |then: usize| {
                    let then = letters[0].at(then);
                    match kind {
                        LETTERS => was.style_at(then) == now.document.style_at(at),
                        _ => was.paragraph_at(then) == now.document.paragraph_at(at),
                    }
                };
                if let Some(run) = same(count, &ends, &is) {
                    new.runs[kind][i].0.clone_from(&old.runs[kind][run].0);
                }
            }
        }
        // Its frames, and what is said of all of it.
        new.more.clone_from(&old.more);
        new.frames.clone_from(&old.frames);
        let at = self.find(&own)?;
        self.data.splice(at, new.written());
        self.changed = true;
        Some(())
    }

    /// One more text; its number.
    pub fn add(&mut self, new: &IllustratorText, cmyk: bool) -> Option<usize> {
        let count = |list: Range<usize>, data: &[u8]| Some(items(data, list)?.len());
        let stories = self.find(&[Key(1), Key(1)])?;
        let story = count(stories, &self.data)?;
        let mut own = self.taken_in(new, cmyk)?;
        let frames = [Key(0), Key(8), Key(0)];
        // (It has none where no text has been in the document.)
        let frame = count(self.find(&frames)?, &self.data)?;
        let data = illustrator_text_data(std::slice::from_ref(new)).ok()?;
        let of_new = find(&data, &[Key(0), Key(8), Key(0), Item(0)])?;
        let list = self.find(&frames)?;
        self.put_last(list, &data[of_new]);
        own.frames = format!("[ << /0 {frame} >> ]").into_bytes();
        let list = self.find(&[Key(1), Key(1)])?;
        self.put_last(list, &own.written());
        self.changed = true;
        Some(story)
    }

    /// A new text's story, its letters in fonts of this document.
    fn taken_in(&mut self, text: &IllustratorText, cmyk: bool) -> Option<Story> {
        let data = illustrator_text_data(std::slice::from_ref(text)).ok()?;
        let fonts = [Key(0), Key(1), Key(0)];
        let new = items(&data, find(&data, &fonts)?)?;
        let name = [Key(0), Key(0), Key(0)];
        let mut numbers = Vec::with_capacity(new.len());
        for font in new {
            let font = &data[font];
            let named = |font: &[u8]| Some(letters(&font[find_in(font, &name)?]));
            let wanted = named(font)?;
            let there = items(&self.data, self.find(&fonts)?)?;
            let known = there
                .iter()
                .position(|f| named(&self.data[f.clone()]).as_ref() == Some(&wanted));
            let number = match known {
                Some(number) => number,
                None => {
                    let list = self.find(&fonts)?;
                    self.put_last(list, font);
                    self.changed = true;
                    there.len()
                }
            };
            numbers.push(number);
        }
        let story = find(&data, &[Key(1), Key(1), Item(0)])?;
        let mut story = Story::of(data[story].to_vec())?;
        for (sheet, _) in &mut story.runs[LETTERS] {
            let at = find_in(sheet, &[Key(0), Key(6), Key(0)])?;
            let font: usize = std::str::from_utf8(&sheet[at.clone()])
                .ok()?
                .trim()
                .parse()
                .ok()?;
            sheet.splice(at, numbers.get(font)?.to_string().into_bytes());
            if cmyk {
                in_inks(sheet);
            }
        }
        Some(story)
    }

    /// Puts `item` at the end of the list there.
    fn put_last(&mut self, list: Range<usize>, item: &[u8]) {
        let end = list.end - 1;
        let mut new = b" ".to_vec();
        new.extend_from_slice(item);
        new.push(b' ');
        self.data.splice(end..end, new);
    }

    /// `file` with the texts as they are now, where it had them. (What is before them can be
    /// another by then: artboards.)
    pub fn write(&self, file: &mut Vec<u8>) {
        if !self.changed {
            return;
        }
        let Some((there, _)) = packed_in(file, self.what) else {
            return;
        };
        let packed = packed(&self.data);
        let mut out = Vec::with_capacity(packed.len() + packed.len() / 40);
        for (i, line) in packed.chunks(LINE).enumerate() {
            if i > 0 {
                out.extend_from_slice(&self.line_end);
            }
            out.push(b'%');
            out.extend_from_slice(line);
        }
        file.splice(there, out);
    }
}

/// Where the packed data are in `file` that come after `what`, and how lines end there.
fn packed_in<'f>(file: &'f [u8], what: &[u8]) -> Option<(Range<usize>, &'f [u8])> {
    let begins = parts::find(file, 0, what)? + what.len();
    let line_end = match file.get(begins..begins + 2)? {
        b"\r\n" => 2,
        _ => 1,
    };
    let from = begins + line_end;
    Some((from..parts::find(file, from, b"~>")?, &file[begins..from]))
}

/// What `frame` says how it lies, and where in it; nothing is where it would be.
fn matrix(frame: &[u8]) -> Option<(Range<usize>, Affine)> {
    let mut scan = Scan { data: frame, at: 0 };
    scan.past(b"<<")?;
    // (Its keys are in order: the matrix is before what comes after it.)
    loop {
        scan.space();
        let at = scan.at;
        let key = scan.a_key();
        if key.is_none_or(|key| key > 2) {
            return Some((at..at, Affine::IDENTITY));
        }
        scan.space();
        let value = scan.at;
        scan.value()?;
        if key == Some(2) {
            let text = std::str::from_utf8(&frame[value..scan.at]).ok()?;
            let list = text.trim().strip_prefix('[')?.strip_suffix(']')?;
            let all: Vec<f64> = numbers(list).collect();
            return Some((at..scan.at, Affine::new(all.try_into().ok()?)));
        }
    }
}

/// Where in the data of a document the way of keys and numbers leads.
fn find(data: &[u8], way: &[Step]) -> Option<Range<usize>> {
    follow(Scan { data, at: 0 }, way, true)
}

/// The same from a value on.
fn find_in(value: &[u8], way: &[Step]) -> Option<Range<usize>> {
    follow(Scan { data: value, at: 0 }, way, false)
}

fn follow(mut scan: Scan<'_>, way: &[Step], mut whole: bool) -> Option<Range<usize>> {
    for step in way {
        match step {
            Key(key) => scan.key(*key, whole)?,
            Item(at) => {
                scan.past(b"[")?;
                for _ in 0..*at {
                    scan.value()?;
                }
                scan.space();
                if scan.is(b"]") {
                    return None;
                }
            }
        }
        whole = false;
    }
    let from = scan.at;
    scan.value()?;
    Some(from..scan.at)
}

/// Where the values of a list are.
fn items(data: &[u8], list: Range<usize>) -> Option<Vec<Range<usize>>> {
    let mut scan = Scan {
        data: &data[..list.end],
        at: list.start,
    };
    scan.past(b"[")?;
    let mut out = Vec::new();
    loop {
        scan.space();
        if scan.is(b"]") {
            return Some(out);
        }
        let from = scan.at;
        scan.value()?;
        out.push(from..scan.at);
    }
}

/// What a `(…)` says.
fn letters(text: &[u8]) -> String {
    let inside = text.get(1..text.len().saturating_sub(1));
    let mut bytes = Vec::with_capacity(text.len());
    let mut all = inside.unwrap_or_default().iter();
    while let Some(b) = all.next() {
        bytes.extend(if *b == b'\\' { all.next() } else { Some(b) });
    }
    match bytes.strip_prefix(b"\xfe\xff") {
        Some(wide) => {
            let pairs = wide.as_chunks::<2>().0.iter();
            let units: Vec<u16> = pairs.map(|p| u16::from_be_bytes(*p)).collect();
            String::from_utf16_lossy(&units)
        }
        None => bytes.iter().map(|b| char::from(*b)).collect(),
    }
}

/// The colors of a letter as inks: in a CMYK document they are such.
fn in_inks(sheet: &mut Vec<u8>) {
    for paint in [53, 54] {
        let way = [Key(0), Key(6), Key(paint), Key(0)];
        let Some(at) = find_in(sheet, &way) else {
            continue;
        };
        let said = String::from_utf8_lossy(&sheet[at.clone()]).into_owned();
        let list = said.split_once('[').and_then(|(_, l)| l.split_once(']'));
        let numbers: Vec<f64> = list.map_or(Vec::new(), |(l, _)| numbers(l).collect());
        if let [a, r, g, b] = numbers[..] {
            let [c, m, y, k] = super::save::plain_inks([r, g, b]);
            let all = [a, c, m, y, k].map(|v| format!("{v:.6}")).join(" ");
            sheet.splice(at, format!("<< /0 2 /1 [ {all} ] >>").into_bytes());
        }
    }
}

/// Where the letters of a text are, counted as the engine does: in halves of the large ones.
struct Letters(Vec<usize>);

impl Letters {
    fn of(text: &str) -> Self {
        let all = text.chars().enumerate();
        let units = all.flat_map(|(i, c)| std::iter::repeat_n(i, c.len_utf16()));
        Letters(units.collect())
    }

    fn len(&self) -> usize {
        self.0.len()
    }

    /// The letter at a place of the engine's; after the last one the one after it.
    fn at(&self, unit: usize) -> usize {
        let after = self.0.last().map_or(0, |last| last + 1);
        self.0.get(unit).copied().unwrap_or(after)
    }
}

/// The two kinds of runs a story has.
const LETTERS: usize = 0;
const PARAGRAPHS: usize = 1;

/// A text's part of the data, taken apart.
struct Story {
    /// The `(…)`.
    text: Vec<u8>,
    /// How letters and paragraphs look, and of how many each is.
    runs: [Vec<(Vec<u8>, usize)>; 2],
    /// Kerning by hand.
    kerning: Option<Vec<u8>>,
    /// Options of all of it.
    more: Option<Vec<u8>>,
    /// The list of the frames it is in.
    frames: Vec<u8>,
}

impl Story {
    fn of(data: Vec<u8>) -> Option<Self> {
        let get = |way: &[Step]| find_in(&data, way).map(|at| data[at].to_vec());
        let runs = |key: u32| {
            let list = find_in(&data, &[Key(0), Key(key), Key(0)]);
            let all = list.and_then(|list| items(&data, list)).unwrap_or_default();
            let one = |at: Range<usize>| {
                let run = &data[at];
                let count = std::str::from_utf8(&run[find_in(run, &[Key(1)])?]).ok()?;
                let sheet = run[find_in(run, &[Key(0)])?].to_vec();
                Some((sheet, count.trim().parse().ok()?))
            };
            all.into_iter().map(one).collect::<Option<Vec<_>>>()
        };
        Some(Story {
            text: get(&[Key(0), Key(0)])?,
            runs: [runs(6)?, runs(5)?],
            kerning: get(&[Key(0), Key(8)]),
            more: get(&[Key(0), Key(10)]),
            frames: get(&[Key(1), Key(0)])?,
        })
    }

    /// Where the runs end.
    fn ends(&self, kind: usize) -> Vec<usize> {
        let mut at = 0;
        let ends = self.runs[kind].iter().map(|(_, count)| {
            at += count;
            at
        });
        ends.collect()
    }

    fn written(&self) -> Vec<u8> {
        let mut out = b"<< /0 << /0 ".to_vec();
        out.extend_from_slice(&self.text);
        for (key, kind) in [(5, PARAGRAPHS), (6, LETTERS)] {
            out.extend_from_slice(format!(" /{key} << /0 [ ").as_bytes());
            for (sheet, count) in &self.runs[kind] {
                out.extend_from_slice(b"<< /0 ");
                out.extend_from_slice(sheet);
                out.extend_from_slice(format!(" /1 {count} >> ").as_bytes());
            }
            out.extend_from_slice(b"] >>");
        }
        for (key, more) in [(8, &self.kerning), (10, &self.more)] {
            if let Some(more) = more {
                out.extend_from_slice(format!(" /{key} ").as_bytes());
                out.extend_from_slice(more);
            }
        }
        out.extend_from_slice(b" >> /1 << /5 0 /0 ");
        out.extend_from_slice(&self.frames);
        out.extend_from_slice(b" >> >>");
        out
    }
}

/// ASCII85, without what ends it.
fn packed(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 4 * 5 + 5);
    for chunk in data.chunks(4) {
        let mut four = [0; 4];
        four[..chunk.len()].copy_from_slice(chunk);
        let mut number = u32::from_be_bytes(four);
        if number == 0 && chunk.len() == 4 {
            out.push(b'z');
            continue;
        }
        let mut five = [0; 5];
        for digit in five.iter_mut().rev() {
            *digit = b'!' + (number % 85) as u8;
            number /= 85;
        }
        out.extend_from_slice(&five[..chunk.len() + 1]);
    }
    out
}

struct Scan<'d> {
    data: &'d [u8],
    at: usize,
}

impl Scan<'_> {
    fn space(&mut self) {
        let rest = &self.data[self.at.min(self.data.len())..];
        let end = rest.iter().position(|b| !b.is_ascii_whitespace());
        self.at += end.unwrap_or(rest.len());
    }

    fn is(&self, what: &[u8]) -> bool {
        self.data[self.at.min(self.data.len())..].starts_with(what)
    }

    fn past(&mut self, what: &[u8]) -> Option<()> {
        self.space();
        self.is(what).then(|| self.at += what.len())
    }

    /// A key, if one is here: `/12`.
    fn a_key(&mut self) -> Option<u32> {
        let rest = self.data.get(self.at..)?.strip_prefix(b"/")?;
        let end = rest.iter().position(|b| !b.is_ascii_digit());
        let digits = &rest[..end.unwrap_or(rest.len())];
        let key = std::str::from_utf8(digits).ok()?.parse().ok()?;
        self.at += 1 + digits.len();
        Some(key)
    }

    /// To the value of `key` of the dictionary that is here; `whole`: of the data.
    fn key(&mut self, key: u32, whole: bool) -> Option<()> {
        if !whole {
            self.past(b"<<")?;
        }
        loop {
            self.space();
            let this = self.a_key()?;
            self.space();
            if this == key {
                return Some(());
            }
            self.value()?;
        }
    }

    /// Past a value.
    fn value(&mut self) -> Option<()> {
        self.space();
        let mut deep = 0_usize;
        loop {
            self.space();
            if self.is(b"<<") {
                (deep, self.at) = (deep + 1, self.at + 2);
            } else if self.is(b">>") {
                (deep, self.at) = (deep.checked_sub(1)?, self.at + 2);
            } else if self.is(b"[") {
                (deep, self.at) = (deep + 1, self.at + 1);
            } else if self.is(b"]") {
                (deep, self.at) = (deep.checked_sub(1)?, self.at + 1);
            } else if self.is(b"(") {
                self.string()?;
            } else {
                // (A key, a name, a number.)
                let rest = self.data.get(self.at..).filter(|r| !r.is_empty())?;
                let ends = |b: &u8| b.is_ascii_whitespace() || b"[]<>(".contains(b);
                let end = rest[1..].iter().position(|b| ends(b) || *b == b'/');
                self.at += 1 + end.unwrap_or(rest.len() - 1);
            }
            if deep == 0 {
                return Some(());
            }
        }
    }

    /// Past `(…)`: any bytes, a bracket in it is behind a `\`.
    fn string(&mut self) -> Option<()> {
        self.at += 1;
        loop {
            match self.data.get(self.at)? {
                b'\\' => self.at += 2,
                b')' => {
                    self.at += 1;
                    return Some(());
                }
                _ => self.at += 1,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATA: &str = " /98 << /0 14 >> /0 << /1 (a \\) b) /8 << /0 [ \
        << /0 << /97 (x) /0 [ 7991.0 8341.0 ] /2 << /2 [ 1.0 0.0 0.0 1.0 80.0 230.5 ] >> >> >> \
        << /0 << /97 (y) /1 << /0 [ 1.0 ] >> /2 << /0 1 /7 18.0 >> >> >> ] >> >> \
        /1 << /0 0 /1 [ << /0 << /0 (one) >> /1 << /4 /nil /0 [ << /0 1 >> ] >> >> \
        << /1 << /0 [ << /0 0 >> ] >> >> << /1 << /0 [ << /0 0 >> << /0 1 >> ] >> >> ] >>";

    fn file() -> Vec<u8> {
        let mut out = b"%!PS\r/AI11TextDocument : /ASCII85Decode ,\r".to_vec();
        for (i, line) in packed(DATA.as_bytes()).chunks(LINE).enumerate() {
            if i > 0 {
                out.push(b'\r');
            }
            out.push(b'%');
            out.extend_from_slice(line);
        }
        out.extend_from_slice(b"~>\r100 200 /RulerOrigin ,\r;\r%%EndSetup\r");
        out
    }

    #[test]
    fn a_text_is_told_where_it_is() {
        let file = file();
        let mut engine = Engine::read(&file).unwrap();
        assert_eq!(String::from_utf8(engine.data.clone()).unwrap(), DATA);
        assert!(engine.knows(0) && engine.knows(1));
        // One goes on in another frame, one is not there.
        assert!(!engine.knows(2) && !engine.knows(3));
        let mut same = file.clone();
        engine.write(&mut same);
        assert_eq!(same, file);
        // The second text is in the first frame, which has a matrix; the other has none.
        engine.place(1, Affine::translate((10.0, 20.0))).unwrap();
        engine.place(0, Affine::scale(2.0)).unwrap();
        let mut out = file.clone();
        engine.write(&mut out);
        let now = Engine::read(&out).unwrap();
        let text = String::from_utf8(now.data).unwrap();
        let first = "/2 [ 1.000000 0.000000 0.000000 1.000000 90.000000 250.500000 ] >>";
        // (Twice as large about the ruler's origin.)
        let second = "/2 << /0 1 /2 [ 2.000000 0.000000 0.000000 2.000000 -100.000000 \
                      -200.000000 ] /7 18.0 >>";
        assert!(text.contains(first) && text.contains(second), "{text}");
        assert!(out.ends_with(b"~>\r100 200 /RulerOrigin ,\r;\r%%EndSetup\r"));
    }
}
