//! The places of texts in the text engine's data: all texts of a document are in one piece, in a
//! format of its own (`/0 << /1 [ 1.0 (…) ] >>`, keys that are numbers). Only the numbers that say
//! where a text is are written; all else stays byte for byte.
//!
//! Measured in Illustrator 30.4: a text follows the matrix of its frame (`/2` of the frame's `/2`),
//! one in a box or on a path also its outline in the object. Numbers have a point: `1 0 0 1` is
//! read as four whole numbers, and the text is gone.

use std::ops::Range;

use bae_vector::kurbo::Affine;

use super::look::numbers;

const BEGINS: &[u8] = b"/AI11TextDocument : /ASCII85Decode ,";
/// Characters of a line.
const LINE: usize = 100;

/// The texts of a document.
pub(super) struct Engine {
    data: Vec<u8>,
    /// Where they are packed in the file's data.
    packed: Range<usize>,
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
        let find = |from: usize, what: &[u8]| {
            let at = file[from..].windows(what.len()).position(|w| w == what)?;
            Some(from + at)
        };
        let begins = find(0, BEGINS)? + BEGINS.len();
        let line_end: &[u8] = match file.get(begins..begins + 2)? {
            b"\r\n" => b"\r\n",
            [b'\n', _] => b"\n",
            _ => b"\r",
        };
        let from = begins + line_end.len();
        let to = find(from, b"~>")?;
        let packed: Vec<u8> = (file[from..to].split(|b| matches!(b, b'\r' | b'\n')))
            .flat_map(|line| line.strip_prefix(b"%").unwrap_or(line))
            .copied()
            .collect();
        let after = String::from_utf8_lossy(&file[to..file.len().min(to + 200)]).into_owned();
        let mut lines = after.split(['\r', '\n']);
        let mut ruler = numbers(lines.find_map(|l| l.strip_suffix(" /RulerOrigin ,"))?);
        Some(Engine {
            data: crate::pdf::file::ascii85(&packed).ok()?,
            packed: from..to,
            line_end: line_end.to_vec(),
            ruler: [ruler.next()?, ruler.next()?],
            changed: false,
        })
    }

    /// Where in the data the way of keys and numbers leads.
    fn find(&self, way: &[Step]) -> Option<Range<usize>> {
        let mut scan = Scan {
            data: &self.data,
            at: 0,
        };
        let mut whole = true;
        for step in way {
            match step {
                Key(key) => scan.key(*key, whole)?,
                Item(at) => {
                    scan.past(b"[")?;
                    for _ in 0..*at {
                        scan.value()?;
                    }
                    scan.space();
                }
            }
            whole = false;
        }
        let from = scan.at;
        scan.value()?;
        Some(from..scan.at)
    }

    /// Where the frame of a text says how it lies. `None`: the text goes on in another one, or it
    /// is not there.
    fn frame(&self, story: usize) -> Option<Range<usize>> {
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
        self.find(&[Key(0), Key(8), Key(0), Item(frame), Key(0), Key(2)])
    }

    /// Whether [`Engine::place`] can.
    pub fn knows(&self, story: usize) -> bool {
        self.frame(story).is_some()
    }

    /// Does `by` to a text, in the drawing, where coordinates go down.
    pub fn place(&mut self, story: usize, by: Affine) -> Option<()> {
        let frame = self.frame(story)?;
        let mut scan = Scan {
            data: &self.data[frame.clone()],
            at: 0,
        };
        scan.past(b"<<")?;
        // (Its keys are in order: the matrix is before what comes after it.)
        let (at, was) = loop {
            scan.space();
            let at = scan.at;
            let key = scan.a_key();
            if key.is_none_or(|key| key > 2) {
                break (at..at, Affine::IDENTITY);
            }
            scan.space();
            let value = scan.at;
            scan.value()?;
            if key == Some(2) {
                let text = std::str::from_utf8(&scan.data[value..scan.at]).ok()?;
                let list = text.trim().strip_prefix('[')?.strip_suffix(']')?;
                let all: Vec<f64> = numbers(list).collect();
                break (at..scan.at, Affine::new(all.try_into().ok()?));
            }
        };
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

    /// `file` with the texts as they are now; it begins as the one they were read from.
    pub fn write(&self, file: &mut Vec<u8>) {
        if !self.changed {
            return;
        }
        let packed = packed(&self.data);
        let mut out = Vec::with_capacity(packed.len() + packed.len() / 40);
        for (i, line) in packed.chunks(LINE).enumerate() {
            if i > 0 {
                out.extend_from_slice(&self.line_end);
            }
            out.push(b'%');
            out.extend_from_slice(line);
        }
        file.splice(self.packed.clone(), out);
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
