//! Which block is where: the pixels of a layer, cut in tiles, each a block that is kept elsewhere
//! and known by its name ([`BlockName`]; `docs/spec/blocks.md`).
//!
//! Several people paint at once. As with a value of pieces ([`crate::pieces`]) whoever edits
//! writes an edition of their own and takes away the ones they have seen, and whoever reads more
//! of them makes one of them ([`merge`]). Of two who painted in the same place both blocks stay,
//! one after the other: how they go on each other is for who knows what is in them.
//!
//! What was replaced is not listed, however many strokes there were: an edition says which writes
//! its author had seen. One of those that it does not have in a place it covers was replaced.

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::pieces::{Reader, Stamp, Writer};

/// What the keys of editions begin with in an attribute's map.
pub const KEY: &str = "t:";

/// What a block is known by: the start of the BLAKE3 hash of what is in it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockName(pub [u8; 16]);

impl fmt::Display for BlockName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

impl fmt::Debug for BlockName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// Not 32 hexadecimal digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not the name of a block")]
pub struct NotAName;

impl FromStr for BlockName {
    type Err = NotAName;

    fn from_str(text: &str) -> Result<Self, NotAName> {
        let mut out = [0; 16];
        if text.len() != 32 || !text.is_ascii() {
            return Err(NotAName);
        }
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).map_err(|_| NotAName)?;
        }
        Ok(BlockName(out))
    }
}

/// What a tile is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileFormat {
    /// Pixels across, and down.
    pub side: u16,
    pub channels: u8,
    /// Of a channel of a pixel.
    pub bytes: u8,
}

/// What there is in a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Content {
    Block(BlockName),
    /// Nothing: whatever was there is painted away.
    Nothing,
    /// As if nobody had painted: what the tiles lie on, or nothing.
    Beneath,
}

/// A block in a place, as somebody put it there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile {
    /// Column and row.
    pub at: [i32; 2],
    pub content: Content,
    /// It lies under the others, whenever it was put there. (A stroke was taken back under
    /// somebody else's: what was before is put back so.)
    pub ground: bool,
    written: Stamp,
    /// Of several in the same write: the first is 0, and lies on nothing.
    n: u8,
}

impl Tile {
    /// In the order they lie on each other.
    fn order(&self) -> ([i32; 2], bool, Stamp, u8) {
        let [x, y] = self.at;
        ([y, x], !self.ground, self.written, self.n)
    }

    /// The two are the same one, put there once.
    fn is(&self, other: &Tile) -> bool {
        (self.written, self.n) == (other.written, other.n)
    }

    fn row_first(at: [i32; 2]) -> [i32; 2] {
        [at[1], at[0]]
    }
}

/// Blocks by their places.
#[derive(Clone, Debug, PartialEq)]
pub struct Tiles {
    format: TileFormat,
    /// Row by row; in a place in the order they lie on each other.
    tiles: Vec<Tile>,
    /// The write it began with; the default: with the next one.
    began: Stamp,
    /// So many editions are of an earlier beginning and not in it ([`crate::Sublayer::left_out`]).
    pub left_out: usize,
}

impl Tiles {
    /// Without any. Written in place of others it takes the place of all of them, also of what
    /// somebody paints at the same time ([`Tiles::left_out`]): of another format, or size.
    pub fn new(format: TileFormat) -> Self {
        Tiles {
            format,
            tiles: Vec::new(),
            began: Stamp::default(),
            left_out: 0,
        }
    }

    pub fn format(&self) -> TileFormat {
        self.format
    }

    /// Without any, but not begun anew: what is painted on it goes on from it.
    pub(crate) fn emptied(&self) -> Self {
        Tiles {
            tiles: Vec::new(),
            ..self.clone()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    /// Of blocks, not of places.
    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    /// What is at column and row `at`, the lowest first. More than one: several people painted
    /// there and nobody since. None: what the tiles lie on.
    pub fn at(&self, at: [i32; 2]) -> &[Tile] {
        in_place(&self.tiles, at)
    }

    /// What is to be seen at `at`: each on the ones before it, the first on nothing. (Two people
    /// may have put back something under others at the same time: the last counts.)
    pub fn stack(&self, at: [i32; 2]) -> &[Tile] {
        let all = self.at(at);
        let start = all.iter().rposition(|t| t.ground && t.n == 0);
        &all[start.unwrap_or(0)..]
    }

    /// Every place with something in it, row by row.
    pub fn places(&self) -> impl Iterator<Item = &[Tile]> {
        self.tiles.chunk_by(|a, b| a.at == b.at)
    }

    /// Every block that is needed to show it.
    pub fn blocks(&self) -> impl Iterator<Item = BlockName> {
        self.tiles.iter().filter_map(|t| match t.content {
            Content::Block(name) => Some(name),
            Content::Nothing | Content::Beneath => None,
        })
    }

    /// Puts these in place of what is there. (Of two for the same place the last counts.)
    pub fn put(&mut self, new: impl IntoIterator<Item = ([i32; 2], Content)>) {
        let new = new.into_iter().map(|(at, content)| Tile {
            at,
            content,
            ground: false,
            written: Stamp::default(),
            n: 0,
        });
        let mut new: Vec<Tile> = new.collect();
        new.sort_by_key(|t| Tile::row_first(t.at));
        let mut put: Vec<Tile> = Vec::with_capacity(new.len());
        for tile in new {
            match put.last_mut().filter(|last| last.at == tile.at) {
                Some(last) => *last = tile,
                None => put.push(tile),
            }
        }
        // What is there already stays as it is.
        put.retain(|t| !matches!(self.at(t.at), [one] if one.content == t.content));
        let places = put.iter().map(|t| t.at).collect::<Vec<_>>();
        self.replace(&places, put);
    }

    /// `new` in place of all that is in `places`, which are in order, and so are they.
    fn replace(&mut self, places: &[[i32; 2]], new: Vec<Tile>) {
        if places.is_empty() {
            return;
        }
        let had = std::mem::take(&mut self.tiles);
        self.tiles = Vec::with_capacity(had.len() + new.len());
        let mut new = new.into_iter().peekable();
        let mut places = places.iter().map(|at| Tile::row_first(*at)).peekable();
        for tile in had {
            let at = Tile::row_first(tile.at);
            while new.peek().is_some_and(|n| Tile::row_first(n.at) <= at) {
                self.tiles.extend(new.next());
            }
            while places.peek().is_some_and(|p| *p < at) {
                places.next();
            }
            if places.peek() != Some(&at) {
                self.tiles.push(tile);
            }
        }
        self.tiles.extend(new);
    }
}

fn in_place(tiles: &[Tile], at: [i32; 2]) -> &[Tile] {
    let at = Tile::row_first(at);
    let from = tiles.partition_point(|t| Tile::row_first(t.at) < at);
    let count = tiles[from..].partition_point(|t| Tile::row_first(t.at) == at);
    &tiles[from..from + count]
}

/// The places where the two are not the same, in order.
fn differ(a: &[Tile], b: &[Tile]) -> Vec<[i32; 2]> {
    let mut out = Vec::new();
    let mut a = a.chunk_by(|a, b| a.at == b.at).peekable();
    let mut b = b.chunk_by(|a, b| a.at == b.at).peekable();
    let place = |tiles: Option<&&[Tile]>| tiles.map(|t| Tile::row_first(t[0].at));
    loop {
        let (left, right) = (place(a.peek()), place(b.peek()));
        let at = match (left, right) {
            (None, None) => return out,
            (Some(at), None) | (None, Some(at)) => at,
            (Some(l), Some(r)) => l.min(r),
        };
        let of_a = if left == Some(at) { a.next() } else { None };
        let of_b = if right == Some(at) { b.next() } else { None };
        if of_a != of_b {
            out.push([at[1], at[0]]);
        }
    }
}

// ---------------------------------------------------------------- editions

/// Tiles as somebody wrote them, with what others need to put theirs together with them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Edition {
    pub by: Stamp,
    began: Stamp,
    format: TileFormat,
    /// It is about the places in it only, `cleared` among them; else about all there are.
    part: bool,
    /// Of every program that wrote, by its number, the last write its author had seen.
    seen: Vec<(u64, u32)>,
    tiles: Vec<Tile>,
    /// Places with nothing in them any more.
    cleared: Vec<[i32; 2]>,
}

/// So many programs are known by what was seen of them; the others wrote long ago.
const SITES: usize = 256;
/// Up to so many tiles an edition has all of them.
const FEW: usize = 64;

impl Edition {
    fn has_seen(&self, stamp: Stamp) -> bool {
        let at = self
            .seen
            .binary_search_by_key(&stamp.site, |(site, _)| *site);
        at.is_ok_and(|i| self.seen[i].1 >= stamp.edit)
    }

    fn sees(&mut self, site: u64, edit: u32) {
        match self.seen.binary_search_by_key(&site, |(site, _)| *site) {
            Ok(i) => self.seen[i].1 = self.seen[i].1.max(edit),
            Err(i) => self.seen.insert(i, (site, edit)),
        }
    }

    /// Whether it says what is in `at`.
    fn covers(&self, at: [i32; 2]) -> bool {
        let place = Tile::row_first(at);
        !self.part
            || !in_place(&self.tiles, at).is_empty()
            || (self.cleared)
                .binary_search_by_key(&place, |at| Tile::row_first(*at))
                .is_ok()
    }

    fn places(&self) -> impl Iterator<Item = [i32; 2]> {
        let tiles = self.tiles.chunk_by(|a, b| a.at == b.at).map(|t| t[0].at);
        tiles.chain(self.cleared.iter().copied())
    }

    /// In places.
    fn size(&self) -> usize {
        self.places().count()
    }

    pub fn value(&self) -> Tiles {
        Tiles {
            format: self.format,
            tiles: self.tiles.clone(),
            began: self.began,
            left_out: 0,
        }
    }
}

/// What was written where nothing was began with this: several who paint first on an empty layer
/// began together.
const FIRST: Stamp = Stamp { edit: 0, site: 1 };

/// The last beginning among `all`, and the format since then. (Of several who began together, but
/// in different ones, as one of them converted the document: the last one's.)
fn beginning<'e>(all: impl IntoIterator<Item = &'e Edition>) -> Option<(Stamp, TileFormat)> {
    let last = all.into_iter().max_by_key(|e| (e.began, e.by))?;
    Some((last.began, last.format))
}

impl Edition {
    fn is_of(&self, beginning: (Stamp, TileFormat)) -> bool {
        (self.began, self.format) == beginning
    }
}

/// All editions as one, and how many of them are of an earlier beginning.
pub(crate) fn merge(all: &[Edition]) -> Option<(Cow<'_, Edition>, usize)> {
    let last = beginning(all)?;
    let began = last.0;
    let same: Vec<&Edition> = all.iter().filter(|e| e.is_of(last)).collect();
    let left_out = all.len() - same.len();
    if let [one] = same[..]
        && !one.part
    {
        return Some((Cow::Borrowed(one), left_out));
    }
    let full = same.iter().filter(|e| !e.part);
    // Where more than one has something to say. (There is one with all of them nearly always.)
    let first = full.clone().max_by_key(|e| e.by).unwrap_or(&same[0]);
    let others = || same.iter().filter(|e| e.by != first.by);
    let mut places: Vec<[i32; 2]> = others().flat_map(|e| e.places()).collect();
    if others().any(|e| !e.part) {
        places.extend(first.places());
    }
    places.sort_unstable_by_key(|at| Tile::row_first(*at));
    places.dedup();
    let mut tiles: Vec<Tile> = Vec::with_capacity(places.len());
    for at in &places {
        let mut about: Vec<&&Edition> = same.iter().filter(|e| e.covers(*at)).collect();
        about.sort_unstable_by_key(|e| std::cmp::Reverse(e.by));
        let start = tiles.len();
        for edition in &about {
            for tile in in_place(&edition.tiles, *at) {
                let among = |tiles: &[Tile]| tiles.iter().any(|t| t.is(tile));
                // Those that somebody replaced who had seen them are gone.
                let stays = about.iter().all(|other| {
                    !other.has_seen(tile.written) || among(in_place(&other.tiles, *at))
                });
                if stays && !among(&tiles[start..]) {
                    tiles.push(*tile);
                }
            }
        }
        tiles[start..].sort_unstable_by_key(Tile::order);
    }
    let mut value = first.value();
    value.replace(&places, tiles);
    let mut out = Edition {
        by: first.by,
        began,
        format: first.format,
        part: false,
        seen: first.seen.clone(),
        tiles: value.tiles,
        cleared: Vec::new(),
    };
    for edition in &same {
        out.by = out.by.max(edition.by);
        out.sees(edition.by.site, edition.by.edit);
        for (site, edit) in &edition.seen {
            out.sees(*site, *edit);
        }
    }
    Some((Cow::Owned(out), left_out))
}

/// The editions that [`merge`] leaves out.
pub(crate) fn left_out(all: &[Edition]) -> Vec<&Edition> {
    let last = beginning(all);
    let earlier = all
        .iter()
        .filter(|e| last.is_some_and(|last| !e.is_of(last)));
    earlier.collect()
}

/// What an edit writes.
pub(crate) struct Written {
    pub new: Edition,
    /// The editions that has, too: they go.
    pub taken: Vec<Stamp>,
    /// The value as it is now.
    pub value: Tiles,
}

/// What `site` writes to make `to` of what `had` is.
pub(crate) fn edit(had: &[Edition], to: &Tiles, site: u64) -> Written {
    let last = had.iter().map(|e| e.by.edit).max().unwrap_or(0);
    let by = Stamp {
        edit: last.saturating_add(1),
        site,
    };
    let merged = merge(had);
    let left = merged.as_ref().map_or(0, |(_, left_out)| *left_out);
    let now = merged.map(|(now, _)| now);
    let goes_on = |now: &Cow<'_, Edition>| now.began == to.began && now.format == to.format;
    let mut new = Edition {
        by,
        began: if had.is_empty() { FIRST } else { by },
        format: to.format,
        part: false,
        seen: vec![(site, by.edit)],
        tiles: to.tiles.clone(),
        cleared: Vec::new(),
    };
    let Some(now) = now.filter(goes_on) else {
        // Anew: nothing of what was there counts, and all of it is of this write.
        for tile in &mut new.tiles {
            tile.written = by;
        }
        let last = beginning(had);
        let taken = had
            .iter()
            .filter(|e| last.is_some_and(|last| e.is_of(last)));
        return Written {
            value: Tiles {
                left_out: left,
                ..new.value()
            },
            taken: taken.map(|e| e.by).collect(),
            new,
        };
    };
    for tile in &mut new.tiles {
        if tile.written == Stamp::default() {
            tile.written = by;
        }
    }
    // (Those that are new are the last where they are.)
    new.tiles.sort_by_key(Tile::order);
    new.began = now.began;
    new.seen = now.seen.clone();
    new.sees(now.by.site, now.by.edit);
    new.sees(site, by.edit);
    if new.seen.len() > SITES {
        let mut edits: Vec<u32> = new.seen.iter().map(|(_, edit)| *edit).collect();
        edits.sort_unstable();
        let least = edits[edits.len() - SITES];
        new.seen.retain(|(_, edit)| *edit >= least);
    }
    let value = Tiles {
        left_out: left,
        ..new.value()
    };
    let last = (new.began, new.format);
    let same = had.iter().filter(|e| e.is_of(last));
    let (part, taken) = match part_of(&new, &now, same.clone()) {
        Some(part) => part,
        None => (new, same.map(|e| e.by).collect()),
    };
    Written {
        new: part,
        taken,
        value,
    }
}

/// `whole`, just written over `now`, as what was changed alone; and which of `had` that has, too.
/// `None`: it is to be written whole.
fn part_of<'e>(
    whole: &Edition,
    now: &Edition,
    had: impl Iterator<Item = &'e Edition> + Clone,
) -> Option<(Edition, Vec<Stamp>)> {
    if whole.tiles.len() <= FEW || had.clone().all(|e| e.part) {
        return None;
    }
    let mut places = differ(&now.tiles, &whole.tiles);
    // The smaller parts go into it: each time as much is written again as was new, or less than
    // twice. So there are few of them, and little is written.
    let mut parts: Vec<&Edition> = had.filter(|e| e.part).collect();
    parts.sort_by_key(|e| (e.size(), e.by));
    let mut taken = Vec::new();
    for part in parts {
        if part.size() > 2 * places.len() + 8 {
            break;
        }
        places.extend(part.places());
        places.sort_unstable_by_key(|at| Tile::row_first(*at));
        places.dedup();
        taken.push(part.by);
    }
    if places.len() * 4 > whole.tiles.len() {
        return None;
    }
    let mut part = Edition {
        part: true,
        tiles: Vec::with_capacity(places.len()),
        ..whole.clone()
    };
    for at in places {
        match in_place(&whole.tiles, at) {
            [] => part.cleared.push(at),
            tiles => part.tiles.extend(tiles),
        }
    }
    Some((part, taken))
}

// ---------------------------------------------------------------- taking back

/// What an edit changed, to take it back after others went on.
#[derive(Clone, Debug, PartialEq)]
pub struct TilesChange(Vec<PlaceChange>);

#[derive(Clone, Debug, PartialEq)]
struct PlaceChange {
    at: [i32; 2],
    was: Vec<Content>,
    is: Vec<Content>,
}

impl TilesChange {
    /// The blocks it takes away and those it brings.
    pub fn blocks(&self) -> impl Iterator<Item = BlockName> {
        let all = self.0.iter().flat_map(|c| c.was.iter().chain(&c.is));
        all.filter_map(|content| match content {
            Content::Block(name) => Some(*name),
            Content::Nothing | Content::Beneath => None,
        })
    }

    /// `None`: one began anew, and the other is to be put back as it was.
    pub fn between(from: &Tiles, to: &Tiles) -> Option<Self> {
        if from.began != to.began || from.format != to.format {
            return None;
        }
        let what = |tiles: &Tiles, at| tiles.at(at).iter().map(|t| t.content).collect();
        let places = differ(&from.tiles, &to.tiles).into_iter();
        let changes = places.map(|at| PlaceChange {
            at,
            was: what(from, at),
            is: what(to, at),
        });
        Some(TilesChange(changes.collect()))
    }

    /// `now` with the change done to it. Where somebody painted since, theirs stays, on what is
    /// put back.
    pub fn on(&self, now: &Tiles) -> Tiles {
        let mut new = Vec::new();
        for change in &self.0 {
            let [from, to] = [&change.was, &change.is];
            // What this did goes, if it is still there; what others did stays.
            let mut gone = from.clone();
            let mut stay: Vec<Tile> = Vec::new();
            for tile in now.at(change.at) {
                match gone.iter().position(|c| *c == tile.content) {
                    Some(i) => drop(gone.swap_remove(i)),
                    None => stay.push(*tile),
                }
            }
            let back = match to.is_empty() {
                // (Unless somebody's is to lie on it, the place is as it was: with nothing.)
                true if stay.is_empty() => &[][..],
                true => &[Content::Beneath],
                false => to,
            };
            let back = back.iter().zip(0..).map(|(content, n)| Tile {
                at: change.at,
                content: *content,
                ground: true,
                written: Stamp::default(),
                n,
            });
            // An older ground lies under what is put back.
            stay.iter_mut().for_each(|t| t.ground = false);
            new.extend(back.chain(stay));
        }
        let mut out = now.clone();
        let places: Vec<[i32; 2]> = self.0.iter().map(|c| c.at).collect();
        out.replace(&places, new);
        out
    }
}

// ---------------------------------------------------------------- as bytes

const FORMAT: u8 = 1;

pub(crate) fn encode(edition: &Edition) -> Vec<u8> {
    let stamps = [edition.by, edition.began].into_iter();
    let stamps = stamps.chain(edition.tiles.iter().map(|t| t.written));
    let mut w = Writer::of(
        stamps
            .map(|s| s.site)
            .chain(edition.seen.iter().map(|s| s.0)),
    );
    w.byte(FORMAT);
    w.write_sites();
    w.stamp(edition.by);
    w.stamp(edition.began);
    w.number(edition.format.side.into());
    w.byte(edition.format.channels);
    w.byte(edition.format.bytes);
    w.byte(edition.part.into());
    w.number(edition.seen.len() as u64);
    for (site, edit) in &edition.seen {
        let (site, edit) = (*site, *edit);
        w.stamp(Stamp { edit, site });
    }
    let mut last = [0; 2];
    let mut place = |w: &mut Writer, at: [i32; 2]| {
        // The one after it on the right, nearly always.
        let [dx, dy] = [0, 1].map(|i| i64::from(at[i]) - i64::from(last[i]));
        w.signed(dy);
        w.signed(dx);
        last = at;
    };
    w.number(edition.tiles.len() as u64);
    for tile in &edition.tiles {
        place(&mut w, tile.at);
        let content = match tile.content {
            Content::Block(_) => 0,
            Content::Nothing => 1,
            Content::Beneath => 2,
        };
        w.byte(content | u8::from(tile.ground) << 2 | u8::from(tile.n > 0) << 3);
        if tile.n > 0 {
            w.byte(tile.n);
        }
        w.stamp(tile.written);
        if let Content::Block(name) = &tile.content {
            w.bytes(&name.0);
        }
    }
    w.number(edition.cleared.len() as u64);
    for at in &edition.cleared {
        place(&mut w, *at);
    }
    w.done()
}

/// `None`: it is damaged, or of a later version.
pub(crate) fn decode(bytes: &[u8]) -> Option<Edition> {
    let mut r = Reader::of(bytes);
    if r.byte()? != FORMAT {
        return None;
    }
    r.read_sites()?;
    let (by, began) = (r.stamp()?, r.stamp()?);
    let format = TileFormat {
        side: r.number()?.try_into().ok()?,
        channels: r.byte()?,
        bytes: r.byte()?,
    };
    let part = r.byte()? != 0;
    let mut seen = Vec::new();
    for _ in 0..r.count()? {
        let stamp = r.stamp()?;
        seen.push((stamp.site, stamp.edit));
    }
    seen.sort_unstable();
    let mut last = [0i64; 2];
    let mut place = |r: &mut Reader<'_>| {
        let dy = r.signed()?;
        let dx = r.signed()?;
        last = [last[0].checked_add(dx)?, last[1].checked_add(dy)?];
        Some([last[0].try_into().ok()?, last[1].try_into().ok()?])
    };
    let mut tiles = Vec::new();
    for _ in 0..r.count()? {
        let at = place(&mut r)?;
        let flags = r.byte()?;
        let n = if flags & 8 != 0 { r.byte()? } else { 0 };
        let written = r.stamp()?;
        let content = match flags & 3 {
            0 => Content::Block(BlockName(r.chunk::<16>()?)),
            1 => Content::Nothing,
            2 => Content::Beneath,
            _ => return None,
        };
        tiles.push(Tile {
            at,
            content,
            ground: flags & 4 != 0,
            written,
            n,
        });
    }
    let mut cleared = Vec::new();
    for _ in 0..r.count()? {
        cleared.push(place(&mut r)?);
    }
    // (All that looks for a place relies on it.)
    let sorted =
        tiles.is_sorted_by_key(Tile::order) && cleared.is_sorted_by_key(|at| Tile::row_first(*at));
    sorted.then_some(Edition {
        by,
        began,
        format,
        part,
        seen,
        tiles,
        cleared,
    })
}

// ---------------------------------------------------------------- as JSON

/// Which block is where, for agents and exported projects.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct TilesJson {
    /// Pixels across a tile, channels, bytes a channel.
    format: [u16; 3],
    /// Column, row, and the block's name; `null`: painted away.
    tiles: Vec<(i32, i32, Option<String>)>,
}

impl Serialize for Tiles {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let TileFormat {
            side,
            channels,
            bytes,
        } = self.format;
        let tiles = self.tiles.iter().filter_map(|t| match t.content {
            Content::Block(name) => Some((t.at[0], t.at[1], Some(name.to_string()))),
            Content::Nothing => Some((t.at[0], t.at[1], None)),
            Content::Beneath => None,
        });
        TilesJson {
            format: [side, channels.into(), bytes.into()],
            tiles: tiles.collect(),
        }
        .serialize(to)
    }
}

impl<'de> Deserialize<'de> for Tiles {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let json = TilesJson::deserialize(from)?;
        let [side, channels, bytes] = json.format;
        let small = |v: u16| u8::try_from(v).map_err(D::Error::custom);
        let mut out = Tiles::new(TileFormat {
            side,
            channels: small(channels)?,
            bytes: small(bytes)?,
        });
        let mut tiles = Vec::with_capacity(json.tiles.len());
        for (x, y, name) in json.tiles {
            let content = match name {
                Some(name) => Content::Block(name.parse().map_err(D::Error::custom)?),
                None => Content::Nothing,
            };
            tiles.push(([x, y], content));
        }
        out.put(tiles);
        Ok(out)
    }
}

#[cfg(test)]
mod tests;
