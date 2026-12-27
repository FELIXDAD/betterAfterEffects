//! Three-way editing of RIFX. Only the two BAE projections are compared.
//! The bytes being edited are always those of the original file.
use super::{Chunk, Fields, footage_colors, format_error, is_aep, parse_chunks};
use crate::Error;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

type Result<T> = std::result::Result<T, Error>;

/// What is in the file's outermost list.
pub(super) fn body(file: &[u8]) -> Result<&[u8]> {
    if is_aep(file)
        && let Some(len) = Fields(file).u32(4)
        && let Some(data) = file.get(12..8 + len as usize)
    {
        return Ok(data);
    }
    Err(format_error("invalid RIFX size or signature"))
}

/// Apply the difference between two encodings of the imported model to
/// the actual source. Unchanged chunks, padding and trailing data stay verbatim.
pub fn patch(original: &[u8], before: &[u8], after: &[u8]) -> Result<Vec<u8>> {
    patch_filled(original, before, after, &HashSet::new())
}

/// [`patch`], with everything BAE writes of the items and layers in `fill`, whether AE
/// had written it or not: what AE leaves out is where the size of the comp or
/// the source puts it (a position is the comp's centre), and that changed.
pub(super) fn patch_filled(
    original: &[u8],
    before: &[u8],
    after: &[u8],
    fill: &HashSet<u32>,
) -> Result<Vec<u8>> {
    let raw = body(original)?;
    if before == after && fill.is_empty() {
        return Ok(original.to_vec());
    }
    let baseline = body(before)?;
    let current = body(after)?;
    let project = |bytes| parse_chunks(bytes, 0);
    let (theirs, was, is) = (project(raw)?, project(baseline)?, project(current)?);
    let (mut source, mut before) = (HashMap::new(), HashMap::new());
    by_id(&theirs, &mut source);
    by_id(&was, &mut before);
    let files = Files {
        source: &source,
        before: &before,
        fill,
        filling: false,
    };
    let mut out = original[..12].to_vec();
    merge(
        &mut out,
        &units(raw, &theirs)?,
        &units(baseline, &was)?,
        &units(current, &is)?,
        files,
    )?;
    finish(&mut out, 4)?;
    controllers_as_theirs(&mut out, files);
    out.extend_from_slice(&original[12 + raw.len()..]);
    Ok(out)
}

/// The ids of the items and layers of a file, AE's own of each comp's views
/// among them.
pub(super) fn ids(file: &[u8]) -> HashSet<u32> {
    fn collect(chunks: &[Chunk<'_>], out: &mut HashSet<u32>) {
        for c in chunks {
            out.extend(match &c.id {
                b"idta" => Fields(c.data).u32(16),
                b"ldta" => Fields(c.data).u32(0),
                _ => None,
            });
            collect(&c.children, out);
        }
    }
    let mut out = HashSet::new();
    if let Some(chunks) = body(file).ok().and_then(|b| parse_chunks(b, 0).ok()) {
        collect(&chunks, &mut out);
    }
    out
}

/// The last of a file's [`ids`].
pub(super) fn last_id(file: &[u8]) -> u32 {
    last_of(ids(file).into_iter())
}

/// The last of `ids`, after which there are others (0: there are none). AE
/// counts from 1; a damaged file may have any number for one.
pub(super) fn last_of(ids: impl Iterator<Item = u32>) -> u32 {
    ids.filter(|id| *id < 1 << 30).max().unwrap_or(0)
}

/// The length of a published property's id: a UUID in letters.
const LEN: usize = 36;

/// The ids in the list of what `comp` publishes, in their order.
fn uuids(comp: &Chunk<'_>) -> Vec<[u8; LEN]> {
    let list = comp.list_child(b"CIF3").map_or(&[][..], |l| l.data);
    let is = |w: &[u8]| {
        let dash = |i| matches!(i, 8 | 13 | 18 | 23);
        let hex = |b: &u8| b.is_ascii_hexdigit();
        w.iter()
            .enumerate()
            .all(|(i, b)| if dash(i) { *b == b'-' } else { hex(b) })
    };
    let mut found: Vec<[u8; LEN]> = Vec::new();
    for w in list.windows(LEN).filter(|w| is(w)) {
        let id = w.try_into().expect("its length");
        if !found.contains(&id) {
            found.push(id);
        }
    }
    found
}

/// A number for the ids of the properties the comps of `file` publish:
/// another one when there are others.
pub(super) fn controllers_hash(file: &[u8]) -> u64 {
    let mut items = HashMap::new();
    if let Some(chunks) = body(file).ok().and_then(|b| parse_chunks(b, 0).ok()) {
        by_id(&chunks, &mut items);
        let mut ids: Vec<_> = items.values().flatten().flat_map(|c| uuids(c)).collect();
        ids.sort_unstable();
        return ids.iter().flatten().fold(ids.len() as u64, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
        });
    }
    0
}

/// The properties a comp publishes go by random ids in AE's file, which the
/// layers showing the comp give their values by. What BAE wrote anew has
/// BAE's ids for them.
fn controllers_as_theirs(out: &mut [u8], files: Files<'_>) {
    let mut theirs: HashMap<Vec<u8>, [u8; LEN]> = HashMap::new();
    for (key, comp) in files.before {
        let source = files.source.get(key).copied().flatten();
        if let (Some(comp), Some(source)) = (comp, source) {
            let (ours, their) = (uuids(comp), uuids(source));
            if ours.len() == their.len() {
                let pairs = ours.into_iter().zip(their).filter(|(a, b)| a != b);
                theirs.extend(pairs.map(|(a, b)| (a.to_vec(), b)));
            }
        }
    }
    if theirs.is_empty() {
        return;
    }
    for at in 0..out.len().saturating_sub(LEN) {
        // Every id has dashes here.
        if out[at + 8] == b'-'
            && out[at + 23] == b'-'
            && let Some(id) = theirs.get(&out[at..at + LEN])
        {
            out[at..at + LEN].copy_from_slice(id);
        }
    }
}

/// `file` as AE opens it. What BAE wrote until 0.2 says of a list with more
/// than 4 records that there is room for 4, and leaves a plug-in's sliders
/// without a range: AE takes the file for damaged or incomplete. It leaves some of
/// AE's effects without data of their own ([`super::write::new_state`]): AE stops
/// answering. A comp made between two saves can be without its view records.
/// Shapes drawn in BAE 0.2.0 are without a switch AE draws none without.
/// The paragraphs of a text are one in it ([`crate::aep_text::with_paragraphs`]).
/// The footage has a solid's colors until 0.2.1 ([`footage_colors::mended`]).
/// Until 0.2.2 the sliders of AE's obsolete effects are of a kind AE does not
/// have them in, for which it resets the effect
/// ([`super::write::with_aes_kind`]), and an effect's data can be empty: AE
/// ends at Colorama's. A light does not look at its point of interest, as it
/// does in BAE, and a layer parameter that starts on the effect's own layer is
/// without it: AE has none then ([`with_its_layers`]).
/// `None` when there is nothing to mend, as in every file of AE's.
pub fn mended(file: &[u8]) -> Option<Vec<u8>> {
    let chunks = body(file).ok()?;
    let mut out = file[..12].to_vec();
    if !mend(chunks, &mut out, &[], 0, false) {
        return None;
    }
    finish(&mut out, 4).ok()?;
    out.extend_from_slice(&file[12 + chunks.len()..]);
    // Never a file that cannot be read in the place of one that can.
    parse_chunks(body(&out).ok()?, 0).ok()?;
    Some(out)
}

/// Whether `chunks` end where the last one does: another can follow. (Not in a
/// damaged file, where a length may be off by some bytes.)
fn ends_whole(chunks: &[u8]) -> bool {
    let mut at = 0;
    while let Some(len) = Fields(chunks).u32(at + 4) {
        let end = (at + 8).checked_add(len as usize);
        let Some(end) = end.and_then(|end| end.checked_next_multiple_of(2)) else {
            return false;
        };
        at = end;
    }
    at == chunks.len()
}

/// BAE 0.2.0 numbered the texts of a layer by their place alone, and AE shows
/// the picture it has of a number: these `numbers` (`pgui`, of the text list
/// `text`) are of the content too then, as they are written now. Whether any
/// was such a one. After Effects keeps the number of a text it opened: in a
/// file it saved since, the text is its own and the number stays.
fn number_by_content(text: &[u8], numbers: &mut [u8]) -> bool {
    // An odd length has a byte after it.
    if !super::font_records::by_bae(text.strip_suffix(&[0]).unwrap_or(text)) {
        return false;
    }
    let content = super::write::fingerprint(text).to_be_bytes();
    let mut any = false;
    for number in numbers.as_chunks_mut::<24>().0 {
        let (head, number) = number.split_at_mut(8);
        if head == b"pgui\0\0\0\x10" && number[..8] == [0; 8] && number[8..] != [0; 8] {
            number[..8].copy_from_slice(&content);
            any = true;
        }
    }
    any
}

/// The chunks `raw` written to `out`, mended; whether any was. `sliders`:
/// the parameters of the effect they are in that are sliders. `defines`: they
/// are of an effect's definition, not of one on a layer.
fn mend(raw: &[u8], out: &mut Vec<u8>, sliders: &[&[u8]], depth: usize, defines: bool) -> bool {
    let (mut at, mut mended, mut name) = (0, false, &[][..]);
    // The text last written to `out`: AE knows it by the numbers after it.
    let mut text = 0..0;
    // Where the last name (`tdmn`) is in `out`.
    let mut named = 0;
    while depth <= super::DEEPEST
        && let Some(len) = Fields(raw).u32(at + 4)
        && let start = at + 8
        && let end = start.saturating_add(len as usize)
        && let Some(data) = raw.get(start..end)
    {
        let id = &raw[at..at + 4];
        let from = out.len();
        out.extend_from_slice(&raw[at..start]);
        if id == b"LIST"
            && let Some(text) = data.strip_prefix(b"btdk")
            && let Some(whole) = crate::aep_text::with_paragraphs(text)
        {
            out.extend_from_slice(b"btdk");
            out.extend_from_slice(&whole);
            let size = (whole.len() + 4) as u32;
            out[from + 4..from + 8].copy_from_slice(&size.to_be_bytes());
            mended = true;
        } else if id == b"LIST" && data.strip_prefix(b"aRbs").is_some_and(has_no_data) {
            // Without its value AE has a new effect's.
            out.truncate(named);
            mended = true;
            at = end;
            continue;
        } else if id == b"LIST" && data.get(..4).is_some_and(|kind| kind != b"btdk") {
            let (kind, inside) = data.split_at(4);
            out.extend_from_slice(kind);
            let colors = (kind == b"Pin ").then(|| footage_colors::mended(inside));
            let colors = colors.flatten();
            mended |= colors.is_some();
            let inside = colors.as_deref().unwrap_or(inside);
            let defines = defines || kind == b"EfDf";
            if kind == b"sspc" {
                let whole = (!defines).then(|| with_its_data(name, inside)).flatten();
                mended |= whole.is_some();
                let inside = whole.as_deref().unwrap_or(inside);
                let whole = (!defines).then(|| with_its_layers(inside)).flatten();
                mended |= whole.is_some();
                let inside = whole.as_deref().unwrap_or(inside);
                mended |= mend(inside, out, &sliders_of(inside), depth + 1, defines);
            } else {
                mended |= mend(inside, out, sliders, depth + 1, defines);
            }
            if kind == b"tdbs"
                && sliders.contains(&name)
                && ends_whole(inside)
                && let Some((min, max)) = range_without(inside)
            {
                for (id, v) in [(b"tdum", min), (b"tduM", max)] {
                    out.extend_from_slice(id);
                    out.extend_from_slice(&8u32.to_be_bytes());
                    out.extend_from_slice(&v.to_be_bytes());
                }
                mended = true;
            }
            let size = (out.len() - from - 8) as u32;
            out[from + 4..from + 8].copy_from_slice(&size.to_be_bytes());
            if kind == b"btds" {
                text = from..out.len();
            } else if kind == b"btgu" {
                let (written, numbers) = out.split_at_mut(from + 12);
                mended |= number_by_content(&written[text.clone()], numbers);
            }
        } else {
            out.extend_from_slice(data);
            if id == b"tdmn" {
                (name, named) = (data, from);
            }
            if id == b"pard"
                && let Some(own) =
                    super::write::with_aes_kind(&Fields(name).cstr(0, name.len()), data)
            {
                out[from + 8..].copy_from_slice(&own);
                mended = true;
            }
            if id == b"ldta" && super::write::always_continuous(data) && data[39] & 0x80 == 0 {
                out[from + 8 + 39] |= 0x80;
                mended = true;
            }
            if id == b"ldta" && super::write::light_not_aimed(data) {
                out[from + 8 + 38] |= 0b0100_0100;
                mended = true;
            }
            let head = Fields(data);
            if id == b"lhd3"
                && let (Some(count), Some(step)) = (head.u32(8), head.u32(20))
                && head.u32(28).is_some_and(|room| room < count)
                && step > 0
                && let groups = count.div_ceil(step)
                && let Some(room) = groups.checked_mul(step)
            {
                let head = &mut out[from + 8..];
                head[12..16].copy_from_slice(&groups.to_be_bytes());
                head[28..32].copy_from_slice(&room.to_be_bytes());
                mended = true;
            }
        }
        // The byte after an odd length, as it was.
        at = (end + (len as usize & 1)).min(raw.len());
        out.extend_from_slice(&raw[end..at]);
        if id == b"LIST"
            && let Some(item) = data.strip_prefix(b"Item")
            && let Some(views) = missing_views(item, &raw[at..])
        {
            out.extend(views);
            mended = true;
        }
    }
    out.extend_from_slice(&raw[at..]);
    mended
}

/// The view records of `item` when it has to have some and there are none
/// in what follows it.
fn missing_views(item: &[u8], next: &[u8]) -> Option<Vec<u8>> {
    let list = next.starts_with(b"LIST").then(|| next.get(8..12)).flatten();
    if next.first() == Some(&b'f') || matches!(list, Some(b"FEE " | b"Ewst")) {
        return None;
    }
    let mut at = 0;
    while let Some(len) = Fields(item).u32(at + 4) {
        let start = at + 8;
        if item[at..].starts_with(b"idta") {
            let ty = item.get(start..start + 2)?;
            let ty = u16::from_be_bytes([ty[0], ty[1]]);
            return matches!(ty, 4 | 7).then(|| super::write::item_views(ty));
        }
        at = start.checked_add((len as usize).checked_next_multiple_of(2)?)?;
    }
    None
}

/// The effect `name` (its `tdmn`) with the data AE needs besides its
/// parameters, `None` when it has it or needs none.
fn with_its_data(name: &[u8], sspc: &[u8]) -> Option<Vec<u8>> {
    let name = name.split(|b| *b == 0).next()?;
    let state = super::write::new_state(std::str::from_utf8(name).ok()?)?;
    let (mut at, mut after) = (0, None);
    while let Some(len) = Fields(sspc).u32(at + 4) {
        let end = at + 8 + (len as usize).next_multiple_of(2);
        match (&sspc[at..at + 4], sspc.get(at + 8..at + 12)) {
            (b"sdat", _) => return None,
            // After the values, as AE has it.
            (b"LIST", Some(b"tdgp")) => after = Some(end),
            _ => {}
        }
        at = end;
    }
    let (before, rest) = sspc.split_at_checked(after?)?;
    let len = (state.len() as u32).to_be_bytes();
    Some([before, b"sdat", &len, &state, rest].concat())
}

/// The chunks of `raw`: where each begins and ends, its id and what is in it.
fn pieces(raw: &[u8]) -> impl Iterator<Item = (std::ops::Range<usize>, &[u8], &[u8])> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let len = Fields(raw).u32(at + 4)? as usize;
        let data = raw.get(at + 8..(at + 8).checked_add(len)?)?;
        let from = at;
        at = (at + 8 + len.checked_next_multiple_of(2)?).min(raw.len());
        Some((from..at, &raw[from..from + 4], data))
    })
}

/// An effect (`sspc`) with the layer parameters it lacks whose definition starts them on
/// the effect's own layer, each in its place; `None`: it lacks none, as in AE's files.
fn with_its_layers(sspc: &[u8]) -> Option<Vec<u8>> {
    let list = |kind: &[u8; 4]| {
        let of_kind = |(_, id, data): &(_, &[u8], &[u8])| *id == b"LIST" && data.starts_with(kind);
        pieces(sspc).find(of_kind)
    };
    let (_, _, part) = list(b"parT")?;
    let (values, _, _) = list(b"tdgp")?;
    let text = |name: &[u8]| Fields(name).cstr(0, name.len());
    // The parameters in order, and whether each starts on the effect's own layer.
    let mut order: Vec<(String, bool)> = Vec::new();
    for (_, id, data) in pieces(&part[4..]) {
        match (id, order.last_mut()) {
            (b"tdmn", _) => order.push((text(data), false)),
            (b"pard", Some((_, own))) => {
                let on = Fields(data).u32(128) == Some(bae_model::effect::OWN_LAYER as u32);
                *own = on && data.get(15) == Some(&0);
            }
            _ => {}
        }
    }
    let group = &sspc[values.start + 12..values.end];
    let (mut there, mut first, mut name) = (Vec::new(), None, String::new());
    for (place, id, data) in pieces(group) {
        if id == b"tdmn" {
            name = text(data);
            there.push((place.start, name.clone()));
        } else if name.ends_with("-0000") {
            first = first.or_else(|| data.strip_prefix(b"tdbs"));
        }
    }
    let index = |name: &str| order.iter().position(|(n, _)| n == name);
    let mut out = Vec::new();
    let mut at = 0;
    for (i, (name, own)) in order.iter().enumerate() {
        if !own || name.ends_with("-0000") || there.iter().any(|(_, n)| n == name) {
            continue;
        }
        let next = there.iter().find(|(_, n)| index(n).is_some_and(|n| n > i));
        let place = next.map(|(place, _)| *place)?;
        out.extend_from_slice(&group[at..place]);
        out.extend(super::write::on_own_layer(name, first?)?);
        at = place;
    }
    if out.is_empty() {
        return None;
    }
    out.extend_from_slice(&group[at..]);
    let size = (out.len() as u32 + 4).to_be_bytes();
    let (before, after) = (&sspc[..values.start], &sspc[values.end..]);
    Some([before, b"LIST", &size, b"tdgp", &out, after].concat())
}

/// Whether the one value of an effect's data (`aRbs`) has nothing in it.
fn has_no_data(list: &[u8]) -> bool {
    let chunks = parse_chunks(list, 0).unwrap_or_default();
    let mut values = chunks.iter().filter(|c| c.is(b"aRbp"));
    values.next().is_some_and(|c| c.data.is_empty()) && values.next().is_none()
}

/// The names (`tdmn`) of an effect's parameters that are sliders, by its
/// parameter list.
fn sliders_of(sspc: &[u8]) -> Vec<&[u8]> {
    let chunks = parse_chunks(sspc, 0).unwrap_or_default();
    let part = chunks.iter().find(|c| c.is_list(b"parT"));
    let list = part.map_or(&[][..], |p| &p.children);
    list.windows(2)
        .filter(|w| w[0].is(b"tdmn") && w[1].is(b"pard"))
        .filter(|w| matches!(w[1].data.get(15), Some(1 | 2 | 10)))
        .map(|w| w[0].data)
        .collect()
}

/// The range to give a slider's stream (`tdbs`), `None` when it has one.
fn range_without(stream: &[u8]) -> Option<(f64, f64)> {
    let chunks = parse_chunks(stream, 0).ok()?;
    let find = |id: &[u8; 4]| chunks.iter().find(|c| c.is(id));
    if find(b"tdum").is_some() {
        return None;
    }
    let value = find(b"cdat").and_then(|c| Fields(c.data).f64(0));
    let value = value.filter(|v| v.is_finite()).unwrap_or(0.0);
    Some((value.min(0.0), value.max(100.0)))
}

fn finish(out: &mut Vec<u8>, size: usize) -> Result<()> {
    let len =
        u32::try_from(out.len() - size - 4).map_err(|_| format_error("RIFX size exceeds 4 GiB"))?;
    out[size..size + 4].copy_from_slice(&len.to_be_bytes());
    if len & 1 != 0 {
        out.push(0);
    }
    Ok(())
}

/// What a unit is, for telling it from its siblings.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    /// An item or a layer, by its id.
    Id([u8; 4], u32),
    /// A property, an effect, a mask, a shape …: its matchName. There can be
    /// many alike.
    Property(String),
    /// Any other chunk, by its tag and how many of the tag are before it.
    Chunk([u8; 4], bool, usize),
}

/// Chunks that go together: a property's matchName (`tdmn`) and what follows
/// it up to the next one, an item or layer and its view records, a mark and
/// the JSON it stands for ([`said_next`]), or a single chunk.
struct Unit<'a> {
    key: Key,
    chunks: &'a [Chunk<'a>],
    raw: &'a [u8],
}

/// Whether `c`, after an item or a layer, is of its view records (how the
/// viewer showed it last): many small chunks `f…`, of which BAE writes a few,
/// and two lists. They go with the item: left behind, or two runs in a row, AE
/// takes the file for incomplete.
fn view(c: &Chunk<'_>) -> bool {
    match kind(c) {
        Some(list) => matches!(list, b"Ewst" | b"FEE "),
        None => c.id[0] == b'f',
    }
}

/// Whether `next` is what `c`, a mark of the project's color settings or of a
/// source's, stands for: a text of JSON.
fn said_next(c: &Chunk<'_>, next: &Chunk<'_>) -> bool {
    let project = matches!(&c.id, b"pcms" | b"PwCs" | b"pdvc");
    let source = matches!(&c.id, b"mcsp" | b"Mcsp" | b"ocsp" | b"hdrm");
    (project || source) && next.is(b"Utf8")
}

fn units<'a>(mut bytes: &'a [u8], chunks: &'a [Chunk<'a>]) -> Result<Vec<Unit<'a>>> {
    let mut units = Vec::new();
    let mut counts = HashMap::new();
    let mut ids = HashSet::new();
    let mut at = 0;
    while let Some(c) = chunks.get(at) {
        let tag = c.list.unwrap_or(c.id);
        let id = match &tag {
            b"Item" if c.list.is_some() => c.child(b"idta").and_then(|v| Fields(v.data).u32(16)),
            b"Layr" if c.list.is_some() => c.child(b"ldta").and_then(|v| Fields(v.data).u32(0)),
            _ => Some(0),
        }
        .ok_or_else(|| format_error("missing item or layer id"))?;
        let rest = &chunks[at + 1..];
        let (key, more) = if c.is(b"tdmn") {
            let more = rest.iter().take_while(|c| !c.is(b"tdmn")).count();
            (Key::Property(Fields(c.data).cstr(0, c.data.len())), more)
        } else {
            let viewed = matches!(
                &tag,
                b"Item" | b"Layr" | b"DLay" | b"CLay" | b"SLay" | b"SecL"
            );
            let more = if c.list.is_none() && rest.first().is_some_and(|n| said_next(c, n)) {
                1
            } else {
                rest.iter().take_while(|v| viewed && view(v)).count()
            };
            if id != 0 {
                if !ids.insert((tag, id)) {
                    return Err(format_error("duplicate item or layer id"));
                }
                (Key::Id(tag, id), more)
            } else {
                let count = counts.entry((tag, c.list.is_some())).or_insert(0);
                *count += 1;
                (Key::Chunk(tag, c.list.is_some(), *count - 1), more)
            }
        };
        let chunks = &chunks[at..=at + more];
        let (raw, tail) = bytes
            .split_at_checked(chunks.iter().map(span).sum())
            .ok_or_else(|| format_error("missing chunk padding"))?;
        units.push(Unit { key, chunks, raw });
        bytes = tail;
        at += 1 + more;
    }
    if !bytes.is_empty() {
        return Err(format_error("incomplete chunk header"));
    }
    Ok(units)
}

/// A list's type.
fn kind<'c>(c: &'c Chunk<'_>) -> Option<&'c [u8]> {
    c.list.as_ref().map(|l| &l[..])
}

fn span(c: &Chunk<'_>) -> usize {
    8 + 4 * usize::from(c.list.is_some()) + c.data.len().next_multiple_of(2)
}

/// Which of `theirs` each of `ours` is. Many of a kind are told apart by
/// what they are in full, then by the name they were given, then by their
/// order.
fn matched(ours: &[Unit<'_>], theirs: &[Unit<'_>]) -> Vec<Option<usize>> {
    let mut by_key: HashMap<&Key, Vec<usize>> = HashMap::new();
    for (i, u) in theirs.iter().enumerate() {
        by_key.entry(&u.key).or_default().push(i);
    }
    let mut out = vec![None; ours.len()];
    let same: [fn(&Unit<'_>, &Unit<'_>) -> bool; 3] = [
        |a, b| a.raw == b.raw,
        |a, b| given_name(a).is_some_and(|n| Some(n) == given_name(b)),
        |_, _| true,
    ];
    for same in same {
        for (o, unit) in out.iter_mut().zip(ours) {
            if o.is_none()
                && let Some(free) = by_key.get_mut(&unit.key)
                && let Some(at) = free.iter().position(|&i| same(unit, &theirs[i]))
            {
                *o = Some(free.remove(at));
            }
        }
    }
    out
}

/// The name a property group was given (`tdsn`), `None` for AE's own.
fn given_name<'a>(unit: &Unit<'a>) -> Option<&'a [u8]> {
    fn find<'a>(chunks: &'a [Chunk<'a>]) -> Option<&'a [u8]> {
        chunks.iter().find_map(|c| match c.list {
            Some(kind) if &kind == b"tdgp" => c.child(b"tdsn").map(|n| n.data),
            Some(kind) if &kind == b"sspc" => find(&c.children),
            _ => None,
        })
    }
    find(unit.chunks).filter(|n| !unnamed(n))
}

/// Whether a `tdsn` says that a property has no name of its own.
fn unnamed(tdsn: &[u8]) -> bool {
    let name = tdsn.get(8..).unwrap_or_default();
    name.is_empty() || name.starts_with(b"-_0_/-")
}

/// Every item and layer of a file by its id, where it says which it is.
type ById<'a> = HashMap<Key, Option<&'a Chunk<'a>>>;

fn by_id<'a>(chunks: &'a [Chunk<'a>], out: &mut ById<'a>) {
    for c in chunks {
        let id = match kind(c) {
            Some(b"Item") => c.child(b"idta").and_then(|v| Fields(v.data).u32(16)),
            Some(b"Layr") => c.child(b"ldta").and_then(|v| Fields(v.data).u32(0)),
            _ => None,
        };
        if let (Some(tag), Some(id @ 1..)) = (c.list, id) {
            let at = out.entry(Key::Id(tag, id));
            at.and_modify(|c| *c = None).or_insert(Some(c));
        }
        by_id(&c.children, out);
    }
}

/// Where the items and layers of the source and of the projection before are:
/// one that moved to another folder or comp is changed there, not made anew.
#[derive(Clone, Copy)]
struct Files<'a> {
    source: &'a ById<'a>,
    before: &'a ById<'a>,
    /// Items and layers to write in full, and whether this is in one.
    fill: &'a HashSet<u32>,
    filling: bool,
}

impl Files<'_> {
    /// Whether to go through `c` though BAE has it as it was.
    fn fills(&self, c: &Chunk<'_>) -> bool {
        match kind(c) {
            Some(b"tdgp" | b"sspc" | b"Layr") => self.filling,
            Some(b"Item" | b"Fold" | b"Sfdr") => !self.fill.is_empty(),
            // What the comp publishes, and its own name.
            Some(b"CIF3") => self.filling,
            None => self.filling && matches!(&c.id, b"Utf8" | b"ldta"),
            _ => false,
        }
    }
}

/// `source` with the changes from `before` to `after`.
fn merge(
    out: &mut Vec<u8>,
    source: &[Unit<'_>],
    before: &[Unit<'_>],
    after: &[Unit<'_>],
    files: Files<'_>,
) -> Result<()> {
    // The source has what BAE wrote before in the same order; it can have
    // more (what AE writes at its default too), or less.
    let source_of_before = in_order(before, source);
    let before_of_after = matched(after, before);
    let mut taken = vec![false; source.len()];
    for at in source_of_before.iter().flatten() {
        taken[*at] = true;
    }
    let mut source_of_after = Vec::with_capacity(after.len());
    for (unit, was) in after.iter().zip(&before_of_after) {
        source_of_after.push(match was {
            Some(i) => source_of_before[*i],
            // Not there before, for BAE: the source may have it all the same.
            None => {
                let free =
                    |(i, u): (usize, &Unit<'_>)| (!taken[i] && u.key == unit.key).then_some(i);
                let at = source.iter().enumerate().find_map(free);
                if let Some(at) = at {
                    taken[at] = true;
                }
                at
            }
        });
    }
    // The units in the source's order; where the order changed, those of
    // `after` in the places they have together.
    let mut order: Vec<usize> = (0..source.len()).collect();
    let kept: Vec<(usize, usize)> = before_of_after
        .iter()
        .zip(&source_of_after)
        .filter_map(|(b, s)| Some(((*b)?, (*s)?)))
        .collect();
    if !kept.is_sorted_by_key(|(b, _)| *b) {
        let mut places: Vec<usize> = kept.iter().map(|(_, s)| *s).collect();
        places.sort_unstable();
        for (place, (_, s)) in places.into_iter().zip(&kept) {
            order[place] = *s;
        }
    }
    let after_of_source: HashMap<usize, usize> = source_of_after
        .iter()
        .enumerate()
        .filter_map(|(a, s)| Some(((*s)?, a)))
        .collect();
    let deleted: HashSet<usize> = source_of_before
        .iter()
        .flatten()
        .copied()
        .filter(|s| !after_of_source.contains_key(s))
        .collect();
    let has_layer_views = source.iter().any(|u| {
        u.chunks[0].is_list(b"DLay") && u.chunks.get(1).is_some_and(|v| v.is_list(b"Ewst"))
    });
    let mut written = vec![false; after.len()];
    // What is new goes before what follows it: layers before `DLay`,
    // properties before "ADBE Group End".
    let mut new_before = |out: &mut Vec<u8>, end: usize| -> Result<()> {
        let from = (0..end).rev().take_while(|a| source_of_after[*a].is_none());
        let from = from.last().unwrap_or(end);
        for a in from..end {
            let unit = &after[a];
            let unchanged = before_of_after[a].is_some_and(|b| before[b].raw == unit.raw);
            // AE left it out where BAE writes it: it is as it was.
            if std::mem::replace(&mut written[a], true)
                || unchanged && !files.filling && !matches!(unit.key, Key::Id(..))
            {
                continue;
            }
            insert(out, unit, files, has_layer_views)?;
        }
        Ok(())
    };
    for at in order {
        let unit = &source[at];
        match after_of_source.get(&at) {
            Some(&a) => {
                new_before(out, a)?;
                let was = before_of_after[a].map(|b| &before[b]);
                change(out, unit, was, &after[a], files)?;
            }
            None if deleted.contains(&at) => {}
            None => out.extend_from_slice(unit.raw),
        }
    }
    new_before(out, after.len())
}

/// Which of `source` each of `before` is: AE's file has them in the order
/// BAE read them.
fn in_order(before: &[Unit<'_>], source: &[Unit<'_>]) -> Vec<Option<usize>> {
    let mut places: HashMap<&Key, std::collections::VecDeque<usize>> = HashMap::new();
    for (i, u) in source.iter().enumerate() {
        places.entry(&u.key).or_default().push_back(i);
    }
    let next = |u: &Unit<'_>| places.get_mut(&u.key)?.pop_front();
    before.iter().map(next).collect()
}

/// `unit`, which the source does not have here: as BAE writes it, or, for an
/// item or layer the source has somewhere else, that one with its changes.
fn insert(
    out: &mut Vec<u8>,
    unit: &Unit<'_>,
    files: Files<'_>,
    has_layer_views: bool,
) -> Result<()> {
    let first = &unit.chunks[0];
    let theirs = files.source.get(&unit.key).copied().flatten();
    let was = files.before.get(&unit.key).copied().flatten();
    if let (Some(theirs), Some(was)) = (theirs, was) {
        let filling = matches!(&unit.key, Key::Id(_, id) if files.fill.contains(id));
        change_chunk(out, theirs, Some(was), first, Files { filling, ..files })?;
    } else if matches!(kind(first), Some(b"Item" | b"Sfdr")) {
        // A new folder or comp: what is in it can be from somewhere else.
        out.extend_from_slice(b"LIST");
        let size = out.len();
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(kind(first).unwrap_or_default());
        for inside in units(first.data, &first.children)? {
            insert(out, &inside, files, false)?;
        }
        finish(out, size)?;
    } else {
        out.extend_from_slice(&unit.raw[..span(first)]);
    }
    if has_layer_views
        && first.is_list(b"Layr")
        && unit.chunks.get(1).is_some_and(|c| c.is(b"fvdv"))
    {
        out.extend_from_slice(b"LIST\0\0\0\x04Ewst");
    }
    out.extend_from_slice(&unit.raw[span(first)..]);
    Ok(())
}

/// `source` changed as from `before` (`None`: BAE did not write it, it is at
/// its default) to `after`.
fn change(
    out: &mut Vec<u8>,
    source: &Unit<'_>,
    before: Option<&Unit<'_>>,
    after: &Unit<'_>,
    files: Files<'_>,
) -> Result<()> {
    let filling = match &source.key {
        Key::Id(_, id) => files.fill.contains(id),
        _ => files.filling,
    };
    let files = Files { filling, ..files };
    if before.is_some_and(|b| b.raw == after.raw) && !source.chunks.iter().any(|c| files.fills(c)) {
        out.extend_from_slice(source.raw);
        return Ok(());
    }
    // A setting in JSON: as a whole.
    if let [c, next] = source.chunks
        && said_next(c, next)
    {
        out.extend_from_slice(after.raw);
        return Ok(());
    }
    // What a comp publishes, in another order: its list as it is now.
    if files.filling && source.chunks[0].is_list(b"CIF3") {
        out.extend_from_slice(after.raw);
        return Ok(());
    }
    if let Key::Property(name) = &source.key {
        // The values a layer gives what its comp publishes go by the comp's
        // list, and are named by it.
        if files.filling && name == "ADBE Layer Overrides" {
            out.extend_from_slice(after.raw);
            return Ok(());
        }
        // The chunks after the name, each by its kind.
        let single = |u: &Unit<'_>| -> Vec<(Key, usize)> {
            let mut counts = HashMap::new();
            let chunks = u.chunks.iter().enumerate();
            chunks
                .map(|(i, c)| {
                    let tag = c.list.unwrap_or(c.id);
                    let count = counts.entry(tag).or_insert(0);
                    *count += 1;
                    (Key::Chunk(tag, c.list.is_some(), *count - 1), i)
                })
                .collect()
        };
        let theirs: HashMap<_, _> = single(source).into_iter().collect();
        let was: HashMap<_, _> = before.map(single).into_iter().flatten().collect();
        for (key, i) in single(after) {
            let c = &after.chunks[i];
            let old = was.get(&key).map(|i| &before.expect("has it").chunks[*i]);
            match theirs.get(&key) {
                Some(t) => change_chunk(out, &source.chunks[*t], old, c, files)?,
                None => write(out, c),
            }
        }
        return Ok(());
    }
    let first = before.map(|b| &b.chunks[0]);
    change_chunk(out, &source.chunks[0], first, &after.chunks[0], files)?;
    out.extend_from_slice(&source.raw[span(&source.chunks[0])..]);
    Ok(())
}

/// `c` as it is.
fn write(out: &mut Vec<u8>, c: &Chunk<'_>) {
    out.extend_from_slice(&c.id);
    let size = out.len();
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(c.list.as_ref().map_or(&[][..], |l| l));
    out.extend_from_slice(c.data);
    let len = (out.len() - size - 4) as u32;
    out[size..size + 4].copy_from_slice(&len.to_be_bytes());
    if len & 1 != 0 {
        out.push(0);
    }
}

fn change_chunk(
    out: &mut Vec<u8>,
    source: &Chunk<'_>,
    before: Option<&Chunk<'_>>,
    after: &Chunk<'_>,
    files: Files<'_>,
) -> Result<()> {
    let unchanged = before.is_some_and(|b| b.data == after.data && b.list == after.list);
    if unchanged && !files.fills(source) {
        write(out, source);
        return Ok(());
    }
    // BAE could not write it before and can now: all of it anew.
    if before.is_some_and(|b| b.data.starts_with(super::write::MARK)) && !unchanged {
        write(out, after);
        return Ok(());
    }
    // Groups, items and layers have more in them than BAE knows. A single
    // property (`tdbs` and the lists around it), text and what BAE did not
    // write before are written as they are now.
    let grouped = match kind(source) {
        Some(b"tdgp") => true,
        Some(b"tdbs" | b"om-s" | b"otst" | b"btds" | b"GCst" | b"aRbs" | b"btdk") => false,
        Some(_) => before.is_some(),
        None => false,
    };
    if !grouped || source.list != after.list {
        match (before, source.list) {
            (Some(before), None) if after.list.is_none() => {
                let mut data = Vec::with_capacity(source.data.len());
                leaf(&mut data, &source.id, source.data, before.data, after.data);
                write(
                    out,
                    &Chunk {
                        data: &data,
                        ..source.clone()
                    },
                );
            }
            // A property's name in AE's language, and what is on or off in a
            // group whose switches are as they always are.
            (None, None) if source.is(b"tdsn") && unnamed(after.data) => write(out, source),
            (None, None) if source.is(b"tdsb") && after.data == [0, 0, 0, 1] => write(out, source),
            _ => write(out, after),
        }
        return Ok(());
    }
    out.extend_from_slice(&source.id);
    let size = out.len();
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(source.list.as_ref().map_or(&[][..], |l| l));
    let was = before.map_or((&[][..], &[][..]), |b| (b.data, &b.children[..]));
    merge(
        out,
        &units(source.data, &source.children)?,
        &units(was.0, was.1)?,
        &units(after.data, &after.children)?,
        files,
    )?;
    finish(out, size)
}

// These structures mix model fields with private AE fields. Copy whole
// numbers (including zero bytes) but only changed bits of packed switches.
fn leaf(out: &mut Vec<u8>, tag: &[u8; 4], raw: &[u8], before: &[u8], after: &[u8]) {
    let ranges: &[(usize, usize)] = match tag {
        b"head" => &[(12, 4), (16, 4)],
        b"idta" => &[(58, 1)],
        b"ldta" => &[
            (139, 1),
            (5, 1),
            (8, 4),
            (12, 8),
            (20, 8),
            (28, 8),
            (40, 4),
            (61, 1),
            (64, 32),
            (99, 1),
            (107, 1),
            (108, 4),
            (131, 1),
            (132, 4),
            (160, 4),
        ],
        b"cdta" => &[
            (0, 2),
            (2, 2),
            (164, 8),
            (4, 8),
            (28, 8),
            (36, 8),
            (44, 8),
            (52, 3),
            (140, 2),
            (142, 2),
            (144, 8),
            (156, 4),
            (172, 8),
            (180, 8),
            (196, 4),
            (200, 4),
        ],
        b"sspc" => &[
            (22, 4),
            (30, 4),
            (34, 4),
            (38, 8),
            (50, 4),
            (58, 4),
            (100, 2),
            (116, 6),
            (136, 8),
            (152, 4),
            (160, 8),
            (168, 4),
            (172, 4),
            (176, 4),
            (180, 4),
            (188, 4),
            (192, 4),
            (204, 8),
        ],
        b"opti" if after.starts_with(b"Soli") => &[(10, 4), (14, 4), (18, 4), (22, 4), (26, 256)],
        b"opti" if after.starts_with(b"png!") => &[(18, 4), (22, 4), (58, 264)],
        b"nhed" => &[(15, 1)],
        b"nnhd" => &[(24, 1)],
        b"lhd3" => &[(8, 4), (12, 4), (16, 4), (20, 4), (24, 4), (28, 4)],
        _ => &[],
    };
    // Another kind of record than it was (a footage item's importer), or one
    // that is BAE's throughout.
    if ranges.is_empty() || raw.len() < after.len() || before.len() != after.len() {
        out.extend_from_slice(after);
        return;
    }
    let at = out.len();
    out.extend_from_slice(raw);
    let dst = &mut out[at..];
    for &(start, len) in ranges {
        let range = start..start + len;
        if after.len() < range.end {
            continue;
        }
        // All numbers of a comp or a layer go together: the end of a comp's
        // work area is its duration in AE's file until it is set, a layer's
        // stretch and AE's way to write it as a fraction are two of them.
        if (before[range.clone()] != after[range.clone()] || matches!(tag, b"cdta" | b"ldta"))
            && (tag != b"head" || raw[range.clone()] < after[range.clone()])
        {
            dst[range.clone()].copy_from_slice(&after[range]);
        }
    }
    let flags: &[usize] = match tag {
        b"idta" => &[23],
        b"ldta" => &[37, 38, 39, 103],
        b"cdta" => &[139],
        _ => &[],
    };
    for &i in flags {
        if i < after.len() {
            dst[i] ^= (dst[i] ^ after[i]) & (before[i] ^ after[i]);
        }
    }
    // The rest: single bytes.
    let known = |i: usize| {
        // Never the id: a comp's own views have other ones here.
        let id = match tag {
            b"ldta" => 0..4,
            b"idta" => 16..20,
            _ => 0..0,
        };
        id.contains(&i)
            || flags.contains(&i)
            || ranges.iter().any(|(at, len)| (*at..at + len).contains(&i))
    };
    for i in 0..after.len() {
        if before[i] != after[i] && !known(i) {
            dst[i] = after[i];
        }
    }
}

/// Stage in the destination directory. On overwrite, back up the exact
/// previous bytes, refuse stale edits, then replace the destination atomically.
/// Pass the bytes observed when opening the project for an in-place save.
pub fn save_aep(path: &Path, bytes: &[u8], expected: Option<&[u8]>) -> io::Result<Option<PathBuf>> {
    body(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_micros();
    let temp = path.with_file_name(format!(".bae-{}-{stamp}.tmp", std::process::id()));
    let mut file = File::create_new(&temp)?;
    let result = (|| {
        file.write_all(bytes)?;
        bae_model::durable::sync_file(&file)?;
        drop(file);
        let mut saved = None;
        match fs::symlink_metadata(path) {
            Ok(meta) => {
                if !meta.is_file() {
                    return Err(io::Error::other("the destination is not a regular file"));
                }
                let old = fs::read(path)?;
                if expected.is_some_and(|original| original != old) {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "the project changed on disk",
                    ));
                }
                if !is_aep(&old) {
                    return Err(io::Error::other("the destination is not an AE project"));
                }
                let mut name = path
                    .file_stem()
                    .ok_or_else(|| io::Error::other("missing file name"))?
                    .to_owned();
                name.push(format!(" BAE 备份 {stamp}.aep"));
                let backup = path.with_file_name(name);
                let mut copy = File::create_new(&backup)?;
                copy.write_all(&old)?;
                bae_model::durable::sync_file(&copy)?;
                drop(copy);
                if fs::read(path)? != old {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "the project changed during backup",
                    ));
                }
                fs::rename(&temp, path)?;
                saved = Some(backup);
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound && expected.is_none() => {
                // A concurrent creator must never be overwritten without a backup.
                fs::hard_link(&temp, path)?;
                fs::remove_file(&temp)?;
            }
            Err(e) => return Err(e),
        }
        Ok(saved)
    })();
    if result.is_err() {
        fs::remove_file(temp)?;
    }
    result
}
