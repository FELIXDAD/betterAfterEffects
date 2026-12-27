//! The After Effects a project file is of. `head` begins with the generation of
//! the format, then has the version that wrote the file; from the generation AE
//! knows how long each record is and what is there. A file of an old one with a
//! record of a new one's length is a "chunk in file too big" (#2499), so a file
//! is all of one generation: [`current`] makes one of AE 26 of an older one, as
//! AE 26 does when it opens it.
//!
//! What differs from one to the next was found with files of AE 15.0 to 26.0
//! and AE 26.2.1, which was given each with one thing left out. The table is in
//! `docs/reference/ae/aep-versions.md`.

use super::write::Chunks;
use super::{Chunk, Fields, parse_chunks, update::body};

/// What BAE writes: AE 26.0 build 67.
pub(super) const FORMAT: u32 = 0x0061_0002;
pub(super) const VERSION: u32 = 0x0f10_0643;
/// The generation (the upper half of [`FORMAT`]) of AE 15, the first that
/// [`current`] knows: before it the render queue and more were kept in other ways.
const FIRST_KNOWN: u32 = 0x5c;

/// The length of a layer's record before AE 23 added its matte layer.
const LAYER_BEFORE_23: usize = 160;

fn head(file: &[u8]) -> Option<(u32, u32)> {
    let chunks = parse_chunks(body(file).ok()?, 0).ok()?;
    let head = Fields(chunks.iter().find(|c| c.is(b"head"))?.data);
    Some((head.u32(0)?, head.u32(4)?))
}

/// The After Effects `file` is of ("18.4"), when it is one before 26.
pub fn older(file: &[u8]) -> Option<String> {
    let (format, version) = head(file)?;
    // One reserved bit, a flag, four and three bits of the major version with the
    // system's four between them, four of the minor one.
    let major = (version >> 26 & 15) * 8 + (version >> 19 & 7);
    let minor = version >> 15 & 15;
    (format >> 16 < FORMAT >> 16).then(|| format!("{major}.{minor}"))
}

/// `file` of an older After Effects as one of AE 26, with all that is in it.
/// `None` for one that is of AE 26, or of a time before AE 15.
pub fn current(file: &[u8]) -> Option<Vec<u8>> {
    let (format, _) = head(file)?;
    if !(FIRST_KNOWN..FORMAT >> 16).contains(&(format >> 16)) {
        return None;
    }
    let inside = body(file).ok()?;
    let chunks = parse_chunks(inside, 0).ok()?;
    let mut out = Chunks(file[..12].to_vec());
    let has = |id| chunks.iter().any(|c| c.is(id));
    let (mut number, colors) = (!has(b"mrid"), has(b"acer"));
    for c in &chunks {
        if number && (c.is(b"acer") || !colors && c.is_list(b"Fold")) {
            out.leaf(b"mrid", &[0; 4]);
            number = false;
        }
        if c.is(b"svap") {
            out.leaf(b"svap", &VERSION.to_be_bytes());
        } else if c.is(b"head") {
            let own = c.data.get(8..)?;
            let head = [&FORMAT.to_be_bytes()[..], &VERSION.to_be_bytes(), own].concat();
            out.leaf(b"head", &head);
        } else {
            write(c, &mut out, 0);
        }
    }
    let len = u32::try_from(out.0.len() - 8).ok()?;
    out.0[4..8].copy_from_slice(&len.to_be_bytes());
    out.0.extend_from_slice(&file[12 + inside.len()..]);
    Some(out.0)
}

/// `base`: the ticks in a second of the comp or the layer `c` is in.
fn write(c: &Chunk<'_>, out: &mut Chunks, base: u32) {
    match c.list.as_ref() {
        // Not chunks.
        Some(b"btdk") => out.list(b"btdk", Chunks(c.data.to_vec())),
        Some(kind) => {
            let mut inside = Chunks::default();
            write_all(c, &mut inside, base);
            out.list(kind, inside);
        }
        // Of every marker since: this bit is on.
        None if c.is(b"NmHd") && c.data.len() > 3 => {
            let mut head = c.data.to_vec();
            head[3] |= 4;
            out.leaf(b"NmHd", &head);
        }
        None => out.leaf(&c.id, c.data),
    }
}

/// What is in the list `parent`, with what is new since.
fn write_all(parent: &Chunk<'_>, out: &mut Chunks, base: u32) {
    let comp = parent.child(b"cdta").and_then(|d| Fields(d.data).u32(8));
    let base = comp.unwrap_or(base);
    let has = |id| parent.child(id).is_some();
    let text = parent
        .child(b"CTyp")
        .is_some_and(|t| t.data == [0, 0, 0, 6]);
    let mut above = None;
    for (at, c) in parent.children.iter().enumerate() {
        let next = parent.children.get(at + 1);
        // What a text in the Essential Graphics panel lets be edited.
        if c.is(b"CprC") && text && !has(b"CTov") {
            out.leaf(b"CTov", &[7, 0, 0, 0]);
        }
        if c.is_list(b"Layr") {
            let mut inside = Chunks::default();
            above = layer(c, above, &mut inside, base);
            out.list(b"Layr", inside);
        } else if c.is(b"ldta") {
            out.leaf(b"ldta", &record(c.data, None));
        } else {
            write(c, out, base);
        }
        let new = |id| !next.is_some_and(|n| n.is(id));
        if c.is(b"cdrp") && !has(b"comr") {
            out.leaf(b"comr", &[0]);
        } else if c.is(b"fipl") && new(b"fmpl") {
            out.leaf(b"fmpl", &[0; 2]);
        } else if c.is(b"blsi") && !next.is_some_and(|n| n.is_list(b"tdbs")) {
            // Which source is shown in place of the layer's own: none.
            out.list(b"tdbs", Chunks::no_source(base.max(1)));
        }
    }
}

/// Writes what is in a layer. `above` is the id of the one above it; its own
/// is returned.
fn layer(layer: &Chunk<'_>, above: Option<u32>, out: &mut Chunks, base: u32) -> Option<u32> {
    let record_of = Fields(layer.child(b"ldta").map_or(&[][..], |d| d.data));
    // Its stretch, a fraction: twice as long has twice the ticks.
    let stretch = record_of.i32(8).zip(record_of.i32(108));
    let stretch = stretch.filter(|(n, d)| *n != 0 && *d != 0);
    let base = stretch.map_or(base, |(n, d)| {
        let ticks = u64::from(base) * u64::from(n.unsigned_abs());
        (ticks / u64::from(d.unsigned_abs())) as u32
    });
    for c in &layer.children {
        if c.is(b"ldta") {
            out.leaf(b"ldta", &record(c.data, above));
        } else {
            write(c, out, base);
        }
    }
    record_of.u32(0)
}

/// The record of a layer with the layer that is its matte: before AE 23 the
/// one `above` ([`super::legacy::track_mattes`]).
fn record(data: &[u8], above: Option<u32>) -> Vec<u8> {
    let mut out = data.to_vec();
    if data.len() == LAYER_BEFORE_23 {
        let matte = above.filter(|_| data[107] != 0);
        out.extend(matte.unwrap_or(0).to_be_bytes());
    }
    out
}
