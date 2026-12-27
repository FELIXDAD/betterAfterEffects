//! What the document says of itself in Illustrator's data, before its objects: its artboards, the
//! units of its rulers, its bleed and the resolution of its effects.

use std::hash::{BuildHasher as _, RandomState};

use bae_draw::NewArtboard;
use bae_draw::query;
use bae_model::{PrimPath, Stage};

use super::write::{number, string};
use super::{Boards, parts};

/// `%AI5_RulerUnits`, by the number there.
const UNITS: [&str; 7] = ["in", "mm", "pt", "pc", "cm", "q", "px"];
/// `%AI24_RulerUnitsLarge`: beside points, where it is one of these. (7: feet and inches.)
const LARGE: [(&str, u32); 4] = [("ft", 7), ("m", 8), ("yd", 9), ("ft", 10)];
/// As the drawing has them: left, top, right, bottom.
const BLEED: [(&str, &str); 4] = [
    ("bleed_left", "(BleedLeftValue) ,"),
    ("bleed_top", "(BleedTopValue) ,"),
    ("bleed_right", "(BleedRightValue) ,"),
    ("bleed_bottom", "(BleedBottomValue) ,"),
];
const RESOLUTION: &str = "(dpi.) ,";

/// An artboard: its name, its top left corner, y down, and its size.
#[derive(Clone, Debug, PartialEq)]
struct Board {
    name: String,
    at: [f64; 2],
    size: [f64; 2],
}

/// One, and the lines that say it.
type Written<'a> = (&'a Board, &'a [&'a [u8]]);

/// What of a document is written here.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Setup {
    boards: Vec<Board>,
    units: String,
    bleed: [f64; 4],
    resolution: f64,
}

/// What a file says.
#[derive(Default)]
pub(super) struct Said {
    boards: Boards,
    all: Vec<super::Board>,
    units: Option<usize>,
    large: Option<u32>,
    bleed: [Option<f64>; 4],
    resolution: Option<f64>,
}

impl Said {
    /// Follows a line of the head, without the `%` before it.
    pub fn line(&mut self, line: &str) {
        self.boards.line(line, &mut self.all);
        if let Some(units) = line.strip_prefix("AI5_RulerUnits: ") {
            self.units = units.trim().parse().ok();
        } else if let Some(units) = line.strip_prefix("AI24_RulerUnitsLarge: ") {
            self.large = units.trim().parse().ok();
        } else if line.ends_with(" ,") {
            let value = || line.trim_start_matches('_').split(' ').next()?.parse().ok();
            if line.ends_with(RESOLUTION) {
                self.resolution = value();
            } else if let Some(side) = BLEED.iter().position(|(_, end)| line.ends_with(end)) {
                self.bleed[side] = value();
            }
        }
    }

    pub fn artboards(&mut self) -> Vec<NewArtboard> {
        let all = std::mem::take(&mut self.all).into_iter();
        let one = |board: super::Board| NewArtboard {
            name: Some(board.name),
            size: Some([board.rect.width(), board.rect.height()]),
            origin: Some([board.rect.x0, board.rect.y0]),
        };
        all.map(one).collect()
    }

    pub fn units(&self) -> Option<String> {
        let large = self.large.and_then(|n| LARGE.iter().find(|(_, l)| *l == n));
        let small = || UNITS.get(self.units?).copied();
        large
            .map(|(name, _)| *name)
            .or_else(small)
            .map(str::to_owned)
    }

    pub fn bleed(&self) -> Option<[f64; 4]> {
        let any = self.bleed.iter().any(Option::is_some);
        any.then(|| self.bleed.map(|v| v.unwrap_or(0.0).max(0.0)))
    }

    /// (Illustrator has 72 to 2400.)
    pub fn resolution(&self) -> Option<f64> {
        self.resolution.filter(|r| (1.0..=2400.0).contains(r))
    }
}

impl Setup {
    pub fn of(stage: &Stage, drawing: &PrimPath) -> Option<Self> {
        let view = stage.prim(drawing)?;
        let number = |attr: &str| {
            let value = view.static_value(attr);
            value.and_then(|v| v.as_f64()).unwrap_or(0.0)
        };
        let boards = query::artboards(stage, drawing);
        let boards = boards.iter().filter_map(|b| query::artboard_info(stage, b));
        Some(Setup {
            boards: boards
                .map(|b| Board {
                    name: b.name,
                    at: b.origin,
                    size: b.size,
                })
                .collect(),
            units: query::units(stage, drawing),
            bleed: BLEED.map(|(attr, _)| number(attr)),
            resolution: number("raster:resolution"),
        })
    }

    /// `head`, which says `was`, with `self`. All else of it stays.
    pub fn write(&self, was: &Setup, head: &[u8]) -> Vec<u8> {
        if self == was {
            return head.to_vec();
        }
        let lines: Vec<&[u8]> = head
            .split_inclusive(|b| matches!(b, b'\r' | b'\n'))
            .collect();
        let mut out = Vec::with_capacity(head.len() + 1024);
        let boards = (self.boards != was.boards).then(|| array(&lines)).flatten();
        let mut at = 0;
        while let Some(line) = lines.get(at) {
            let said = bare(line);
            if let Some((from, to)) = boards
                && at == from
            {
                out.extend_from_slice(line);
                self.boards(was, &lines[from + 1..to], &mut out);
                at = to;
                continue;
            }
            match self.instead(was, said) {
                Some(new) => {
                    for new in new {
                        // (With what is before and after it, as it was.)
                        let start = line.len() - bare_start(line).len();
                        out.extend_from_slice(&line[..start]);
                        out.extend_from_slice(new.as_bytes());
                        out.push(b'\r');
                    }
                }
                None => out.extend_from_slice(line),
            }
            at += 1;
        }
        out
    }

    /// What is written for a line that says something else now.
    fn instead(&self, was: &Setup, line: &[u8]) -> Option<Vec<String>> {
        let is = |what: &str| line.ends_with(what.as_bytes());
        let begins = |what: &str| line.starts_with(what.as_bytes());
        let units = self.units != was.units;
        if units && begins("%AI24_RulerUnitsLarge:") {
            return Some(Vec::new());
        }
        if units && begins("%AI5_RulerUnits:") {
            let small = UNITS.iter().position(|u| *u == self.units);
            let mut out = vec![format!("%AI5_RulerUnits: {}", small.unwrap_or(2))];
            let large = LARGE.iter().rev().find(|(name, _)| *name == self.units);
            if let Some((_, n)) = large {
                out.push(format!("%AI24_RulerUnitsLarge: {n}"));
            }
            return Some(out);
        }
        if self.boards != was.boards {
            let first = self.boards.first();
            if let Some(b) = first
                && begins("%AI3_Cropmarks:")
            {
                let [x, y] = b.at;
                let all = [x, -(y + b.size[1]), x + b.size[0], -y].map(number);
                return Some(vec![format!("%AI3_Cropmarks: {}", all.join(" "))]);
            }
            let count = self.boards.len();
            let whole = || {
                std::str::from_utf8(line)
                    .ok()?
                    .split(' ')
                    .next()?
                    .parse()
                    .ok()
            };
            // Which one is in use, and how many there have been.
            if is("/Int (CropAreaActive) ,") {
                let active = whole().unwrap_or(0usize).min(count.saturating_sub(1));
                return Some(vec![format!("{active} /Int (CropAreaActive) ,")]);
            }
            if is("/Int (LastArtboardID) ,") {
                let last = whole().unwrap_or(0usize).max(count);
                return Some(vec![format!("{last} /Int (LastArtboardID) ,")]);
            }
        }
        if self.resolution != was.resolution && is(RESOLUTION) {
            let dpi = self.resolution.round() as i64;
            return Some(vec![format!("{dpi} /Int {RESOLUTION}")]);
        }
        let side = BLEED.iter().position(|(_, end)| is(end))?;
        let changed = self.bleed[side] != was.bleed[side];
        changed.then(|| {
            vec![format!(
                "{} /Real {}",
                number(self.bleed[side]),
                BLEED[side].1
            )]
        })
    }

    /// Each as the one it was; a new one as the first.
    fn boards(&self, was: &Setup, lines: &[&[u8]], out: &mut Vec<u8>) {
        let own = split(lines);
        let mut left: Vec<Option<Written<'_>>> = was.boards.iter().zip(own).map(Some).collect();
        let first = left.first().copied().flatten();
        let mut found: Vec<Option<Written<'_>>> = vec![None; self.boards.len()];
        // (Those that are the same first, then by their names, then by their places.)
        type Same = fn(&Board, &Board) -> bool;
        let same: [Same; 3] = [
            |a, b| a == b,
            |a, b| a.name == b.name,
            |a, b| a.at == b.at && a.size == b.size,
        ];
        for same in same {
            for (now, found) in self.boards.iter().zip(&mut found) {
                if found.is_none() {
                    let one = left
                        .iter_mut()
                        .find(|l| l.is_some_and(|(b, _)| same(now, b)));
                    *found = one.and_then(Option::take);
                }
            }
        }
        for (now, found) in self.boards.iter().zip(found) {
            match (found, first) {
                (Some((was, lines)), _) => now.write(was, lines, false, out),
                (None, Some((was, lines))) => now.write(was, lines, true, out),
                (None, None) => {}
            }
        }
    }
}

impl Board {
    /// As `was` is written in `lines`. `new`: beside it, not in its place.
    fn write(&self, was: &Board, lines: &[&[u8]], new: bool, out: &mut Vec<u8>) {
        if self == was && !new {
            lines.iter().for_each(|l| out.extend_from_slice(l));
            return;
        }
        let ([x, y], [w, h]) = (self.at, self.size);
        let renamed = new || self.name != was.name;
        for (i, line) in lines.iter().enumerate() {
            let next = lines.get(i + 1).map(|l| bare(l));
            let said = bare(line);
            // (What a point is comes after it.)
            let place = |x: f64, y: f64| {
                let relative = said.ends_with(b"/RealPointRelToROrigin");
                relative.then(|| format!("{} {} /RealPointRelToROrigin", number(x), number(-y)))
            };
            let text = match next {
                Some(b"(PositionPoint1) ,") => place(x, y),
                Some(b"(PositionPoint2) ,") => place(x + w, y + h),
                Some(b"(RulerOrigin) ,") => ruler(said, [x - was.at[0], y - was.at[1]]),
                _ => None,
            };
            let text = text.or_else(|| match said {
                _ if said.ends_with(b"/UnicodeString (Name) ,") && renamed => {
                    Some(format!("({}) /UnicodeString (Name) ,", string(&self.name)))
                }
                _ if said.ends_with(b"/Bool (IsArtboardDefaultName) ,") && renamed => {
                    Some("0 /Bool (IsArtboardDefaultName) ,".into())
                }
                _ if said.ends_with(b"/String (ArtboardUUID) ,") && new => {
                    Some(format!("({}) /String (ArtboardUUID) ,", new_id()))
                }
                _ => None,
            });
            match text {
                Some(text) => {
                    out.extend_from_slice(b"%_");
                    out.extend_from_slice(text.as_bytes());
                    out.push(b'\r');
                }
                None => out.extend_from_slice(line),
            }
        }
    }
}

/// `7891 8391 /RealPoint`, moved.
fn ruler(line: &[u8], by: [f64; 2]) -> Option<String> {
    let line = std::str::from_utf8(line)
        .ok()?
        .strip_suffix(" /RealPoint")?;
    let (x, y) = line.split_once(' ')?;
    let at = |v: &str, by: f64| Some(number(v.parse::<f64>().ok()? + by));
    Some(format!("{} {} /RealPoint", at(x, by[0])?, at(y, by[1])?))
}

fn new_id() -> String {
    let [a, b] = [0, 1].map(|n: u8| RandomState::new().hash_one((n, std::time::SystemTime::now())));
    let hex = format!("{a:016x}{b:016x}");
    let part = |from: usize, to: usize| &hex[from..to];
    let ends = [
        part(0, 8),
        part(8, 12),
        part(13, 16),
        part(17, 20),
        part(20, 32),
    ];
    // (As one that is made of random numbers says it.)
    format!(
        "{}-{}-4{}-8{}-{}",
        ends[0], ends[1], ends[2], ends[3], ends[4]
    )
}

fn bare_start(line: &[u8]) -> &[u8] {
    line.strip_prefix(b"%_").unwrap_or(line)
}

/// A line without the `%_` of a comment, and without spaces and its end around it.
fn bare(line: &[u8]) -> &[u8] {
    bare_start(line).trim_ascii()
}

/// How much deeper it is after a line: a fill ends with its own.
fn deeper(line: &[u8]) -> i32 {
    parts::entered(line) - i32::from(line == b"/Def ;")
}

/// The lines the artboards are between.
fn array(lines: &[&[u8]]) -> Option<(usize, usize)> {
    let begin = lines
        .iter()
        .position(|l| l.starts_with(b"%AI9_BeginDocumentData"))?;
    let mut open = Vec::new();
    for (at, line) in lines.iter().enumerate().skip(begin + 1) {
        let line = bare(line);
        match deeper(line) {
            1 => open.push(at),
            -1 => {
                let from = open.pop()?;
                if line == b"; (ArtboardArray) ," {
                    return Some((from, at));
                }
            }
            _ => {}
        }
    }
    None
}

/// The lines of each artboard, of those between.
fn split<'a, 'd>(lines: &'a [&'d [u8]]) -> Vec<&'a [&'d [u8]]> {
    let (mut out, mut depth, mut from) = (Vec::new(), 0, 0);
    for (at, line) in lines.iter().enumerate() {
        depth += deeper(bare(line));
        if depth == 0 {
            out.push(&lines[from..=at]);
            from = at + 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As Illustrator 30.4 writes them, shortened.
    const HEAD: &str = "\
%AI3_Cropmarks: 0 -400 600 0
%AI5_RulerUnits: 2
%AI9_BeginDocumentData
%_/Document :
%_/Dictionary :
%_2 /Real (BleedTopValue) ,
%_1 /Int (CropAreaActive) ,
%_/Array :
%_; (MigratedArtList) ,
%_/Array :
%_/Dictionary :
%_0 0 /RealPointRelToROrigin
%_ (PositionPoint1) ,
%_(Page 1) /UnicodeString (Name) ,
%_600 -400 /RealPointRelToROrigin
%_ (PositionPoint2) ,
%_7891 8391 /RealPoint
%_ (RulerOrigin) ,
%_(one) /String (ArtboardUUID) ,
%_1 /Bool (IsArtboardDefaultName) ,
%_/FillStyle : 0 1 0 0 0 Xy
%_0 XR
%_/Def ; 
%_ (EachArtboardColor) ,
%_; ,
%_/Dictionary :
%_700 0 /RealPointRelToROrigin
%_ (PositionPoint1) ,
%_(Page 2) /UnicodeString (Name) ,
%_800 -100 /RealPointRelToROrigin
%_ (PositionPoint2) ,
%_8591 8391 /RealPoint
%_ (RulerOrigin) ,
%_(two) /String (ArtboardUUID) ,
%_1 /Bool (IsArtboardDefaultName) ,
%_; ,
%_; (ArtboardArray) ,
%_1 /Real (BleedLeftValue) ,
%_300 /Int (dpi.) ,
%_2 /Int (LastArtboardID) ,
%_; /Recorded ,
%_;
%AI9_EndDocumentData
";

    fn said(head: &str) -> Setup {
        let mut said = Said::default();
        let lines = head.split(['\r', '\n']);
        lines
            .filter_map(|l| l.strip_prefix('%'))
            .for_each(|l| said.line(l));
        let boards = said.artboards().into_iter().map(|b| Board {
            name: b.name.unwrap(),
            at: b.origin.unwrap(),
            size: b.size.unwrap(),
        });
        Setup {
            boards: boards.collect(),
            units: said.units().unwrap(),
            bleed: said.bleed().unwrap(),
            resolution: said.resolution().unwrap(),
        }
    }

    fn written(now: &Setup) -> String {
        let head = HEAD.replace('\n', "\r");
        let out = now.write(&said(HEAD), head.as_bytes());
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn what_is_read_is_written() {
        let was = said(HEAD);
        assert_eq!(
            (was.units.as_str(), was.bleed),
            ("pt", [1.0, 2.0, 0.0, 0.0])
        );
        assert_eq!(was.boards.len(), 2);
        assert_eq!(written(&was), HEAD.replace('\n', "\r"));
        // One is moved, one is made; the others stay as they are.
        let mut now = was.clone();
        now.boards[1].at = [650.0, 50.0];
        now.boards.push(Board {
            name: "New (one)".into(),
            at: [0.0, 500.0],
            size: [50.0, 60.0],
        });
        let out = written(&now);
        assert_eq!(said(&out), now);
        assert!(out.contains("%_8541 8441 /RealPoint\r"), "{out}");
        assert!(out.contains("%_7891 8891 /RealPoint\r"), "{out}");
        assert!(out.contains("%_3 /Int (LastArtboardID) ,\r"), "{out}");
        assert_eq!(out.matches("(one) /String").count(), 1);
        assert_eq!(out.matches("/String (ArtboardUUID)").count(), 3);
        // The first is deleted.
        let mut now = was.clone();
        now.boards.remove(0);
        let out = written(&now);
        assert_eq!(said(&out), now);
        assert!(out.contains("%_0 /Int (CropAreaActive) ,\r"), "{out}");
        assert!(out.contains("%AI3_Cropmarks: 700 -100 800 0\r"), "{out}");
        assert!(!out.contains("(one)"), "{out}");
    }

    #[test]
    fn units_bleed_and_resolution_are_written() {
        for units in ["in", "mm", "pt", "pc", "cm", "q", "px", "ft", "yd", "m"] {
            let mut now = said(HEAD);
            now.units = units.into();
            assert_eq!(said(&written(&now)), now);
            let large = written(&now).contains("RulerUnitsLarge");
            assert_eq!(large, ["ft", "yd", "m"].contains(&units), "{units}");
        }
        let mut now = said(HEAD);
        (now.bleed, now.resolution) = ([3.5, 0.0, 0.0, 0.0], 72.0);
        assert_eq!(said(&written(&now)), now);
    }
}
