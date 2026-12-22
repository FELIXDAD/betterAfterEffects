//! Three-way editing of RIFX. Only the two BAE projections are compared.
//! The bytes being edited are always those of the original file.
use super::{Chunk, Fields, format_error, is_aep, parse_chunks};
use crate::Error;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

type Result<T> = std::result::Result<T, Error>;

fn body(file: &[u8]) -> Result<&[u8]> {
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
    let raw = body(original)?;
    if before == after {
        return Ok(original.to_vec());
    }
    let baseline = body(before)?;
    let current = body(after)?;
    let project = |bytes| parse_chunks(bytes, 0);
    let (source, base, next) = (project(raw)?, project(baseline)?, project(current)?);
    let mut moved = Moved::default();
    placed(raw, &source, &mut moved.source);
    placed(baseline, &base, &mut moved.base);
    let mut out = original[..12].to_vec();
    merge(
        &mut out,
        records(raw, &source)?,
        records(baseline, &base)?,
        records(current, &next)?,
        &moved,
    )?;
    finish(&mut out, 4)?;
    out.extend_from_slice(&original[12 + raw.len()..]);
    Ok(out)
}

/// `file` as AE opens it. What BAE wrote until 0.2 says of a list with more
/// than 4 records that there is room for 4, and leaves a plug-in's sliders
/// without a range: AE takes the file for damaged or incomplete. It leaves some of
/// AE's effects without data of their own ([`super::write::new_state`]): AE stops
/// answering. `None` when there is nothing to mend, as in every file of AE's.
pub fn mended(file: &[u8]) -> Option<Vec<u8>> {
    let chunks = body(file).ok()?;
    let mut out = file[..12].to_vec();
    if !mend(chunks, &mut out, &[], 0, false) {
        return None;
    }
    finish(&mut out, 4).ok()?;
    out.extend_from_slice(&file[12 + chunks.len()..]);
    Some(out)
}

/// The chunks `raw` written to `out`, mended; whether any was. `sliders`:
/// the parameters of the effect they are in that are sliders. `defines`: they
/// are of an effect's definition, not of one on a layer.
fn mend(raw: &[u8], out: &mut Vec<u8>, sliders: &[&[u8]], depth: usize, defines: bool) -> bool {
    let (mut at, mut mended, mut name) = (0, false, &[][..]);
    while depth < 64
        && let Some(len) = Fields(raw).u32(at + 4)
        && let start = at + 8
        && let end = start.saturating_add(len as usize)
        && let Some(data) = raw.get(start..end)
    {
        let id = &raw[at..at + 4];
        let from = out.len();
        out.extend_from_slice(&raw[at..start]);
        if id == b"LIST" && data.get(..4).is_some_and(|kind| kind != b"btdk") {
            let (kind, inside) = data.split_at(4);
            out.extend_from_slice(kind);
            let defines = defines || kind == b"EfDf";
            if kind == b"sspc" {
                let whole = (!defines).then(|| with_its_data(name, inside)).flatten();
                mended |= whole.is_some();
                let inside = whole.as_deref().unwrap_or(inside);
                mended |= mend(inside, out, &sliders_of(inside), depth + 1, defines);
            } else {
                mended |= mend(inside, out, sliders, depth + 1, defines);
            }
            if kind == b"tdbs"
                && sliders.contains(&name)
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
        } else {
            out.extend_from_slice(data);
            if id == b"tdmn" {
                name = data;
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
    }
    out.extend_from_slice(&raw[at..]);
    mended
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

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    tag: [u8; 4],
    list: bool,
    id: u32,
    property: String,
    occurrence: usize,
}

struct Record<'a> {
    key: Key,
    chunk: &'a Chunk<'a>,
    raw: &'a [u8],
}

// Include each item's or layer's view records when inserting it. Existing
// view records are copied verbatim, even if their owner changes. A comp or
// layer that was open in a viewer has the longer list of them. Left behind
// when their owner goes, they make AE take the file for incomplete.
fn view(c: &Chunk<'_>) -> bool {
    c.is_list(b"Ewst")
        || c.is_list(b"FEE ")
        || matches!(
            &c.id,
            b"fvdv"
                | b"fiop"
                | b"ftts"
                | b"foac"
                | b"fots"
                | b"fott"
                | b"fovc"
                | b"fovi"
                | b"fiac"
                | b"fits"
                | b"fitt"
                | b"fivc"
                | b"fivi"
                | b"fipc"
                | b"fidi"
                | b"fipl"
                | b"fmpl"
                | b"fimr"
                | b"fips"
                | b"fifl"
        )
}

fn records<'a>(mut bytes: &'a [u8], chunks: &'a [Chunk<'a>]) -> Result<Vec<Record<'a>>> {
    let mut records = Vec::new();
    let mut property = String::new();
    let mut counts = HashMap::new();
    let mut iter = chunks.iter().peekable();
    while let Some(c) = iter.next() {
        let tag = c.list.unwrap_or(c.id);
        let id = match &tag {
            b"Item" if c.list.is_some() => c.child(b"idta").and_then(|v| Fields(v.data).u32(16)),
            b"Layr" if c.list.is_some() => c.child(b"ldta").and_then(|v| Fields(v.data).u32(0)),
            _ => Some(0),
        }
        .ok_or_else(|| format_error("missing item or layer id"))?;
        if c.is(b"tdmn") {
            property = Fields(c.data).cstr(0, c.data.len());
        }
        let mut key = Key {
            tag,
            list: c.list.is_some(),
            id,
            property: property.clone(),
            occurrence: 0,
        };
        let count = counts.entry(key.clone()).or_insert(0);
        key.occurrence = *count;
        *count += 1;
        if id != 0 && key.occurrence != 0 {
            return Err(format_error("duplicate item or layer id"));
        }
        let mut len = span(c);
        if matches!(
            &tag,
            b"Item" | b"Layr" | b"DLay" | b"CLay" | b"SLay" | b"SecL"
        ) {
            while let Some(v) = iter.next_if(|v| view(v)) {
                len += span(v);
            }
        }
        let (raw, tail) = bytes
            .split_at_checked(len)
            .ok_or_else(|| format_error("missing chunk padding"))?;
        records.push(Record { key, chunk: c, raw });
        bytes = tail;
    }
    if !bytes.is_empty() {
        return Err(format_error("incomplete chunk header"));
    }
    Ok(records)
}

/// Every item and layer of the file and of the first projection, wherever it
/// is: one that is somewhere else afterwards (an item dragged into a folder,
/// layers pre-composed) goes there with all the file says of it. The
/// projections leave out what did not change ([`super::write::encode_edits`]).
#[derive(Default)]
struct Moved<'a> {
    source: Places<'a>,
    base: Places<'a>,
}

/// By what it is and its id; `None`: more than one has it.
type Places<'a> = HashMap<([u8; 4], u32), Option<Record<'a>>>;

fn placed<'a>(bytes: &'a [u8], chunks: &'a [Chunk<'a>], places: &mut Places<'a>) {
    // (What cannot be read is an error where it is edited.)
    for r in records(bytes, chunks).into_iter().flatten() {
        let c = r.chunk;
        // What holds items and layers, and nothing else: not into a layer.
        if c.is_list(b"Fold") || c.is_list(b"Sfdr") || c.is_list(b"Item") {
            placed(c.data, &c.children, places);
        }
        if c.is_list(b"Item") || c.is_list(b"Layr") {
            places
                .entry((r.key.tag, r.key.id))
                .and_modify(|other| *other = None)
                .or_insert(Some(r));
        }
    }
}

impl<'a> Moved<'a> {
    /// The record `new` as it is in the file and in the first projection.
    fn from(&self, new: &Record<'_>) -> Option<(&Record<'a>, &Record<'a>)> {
        let key = (new.key.tag, new.key.id);
        let original = self.source.get(&key)?.as_ref()?;
        Some((original, self.base.get(&key)?.as_ref()?))
    }
}

/// `new` where the file had nothing: as it is in the file elsewhere, when it
/// came from there, by itself or in a folder or comp that is new.
fn inserted(
    out: &mut Vec<u8>,
    new: &Record<'_>,
    has_layer_views: bool,
    moved: &Moved<'_>,
) -> Result<()> {
    if let Some((original, old)) = moved.from(new) {
        return edited(out, original, old, new, moved);
    }
    let (c, n) = (new.chunk, span(new.chunk));
    if let Some(ty) = c.list.filter(|ty| matches!(ty, b"Item" | b"Sfdr")) {
        out.extend_from_slice(&c.id);
        let size = out.len();
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&ty);
        for r in records(c.data, &c.children)? {
            inserted(out, &r, has_layer_views, moved)?;
        }
        finish(out, size)?;
    } else {
        out.extend_from_slice(&new.raw[..n]);
    }
    if has_layer_views && c.is_list(b"Layr") && new.raw[n..].starts_with(b"fvdv") {
        out.extend_from_slice(b"LIST\0\0\0\x04Ewst");
    }
    out.extend_from_slice(&new.raw[n..]);
    Ok(())
}

/// `original` with what changed from `old` to `new`.
fn edited(
    out: &mut Vec<u8>,
    original: &Record<'_>,
    old: &Record<'_>,
    new: &Record<'_>,
    moved: &Moved<'_>,
) -> Result<()> {
    if old.raw == new.raw {
        out.extend_from_slice(original.raw);
        return Ok(());
    }
    let (c, a, b) = (original.chunk, old.chunk, new.chunk);
    out.extend_from_slice(&c.id);
    let size = out.len();
    out.extend_from_slice(&[0; 4]);
    if let Some(ty) = c.list {
        out.extend_from_slice(&ty);
        if &ty == b"btdk" {
            out.extend_from_slice(b.data);
        } else {
            merge(
                out,
                records(c.data, &c.children)?,
                records(a.data, &a.children)?,
                records(b.data, &b.children)?,
                moved,
            )?;
        }
    } else {
        leaf(out, &c.id, c.data, a.data, b.data)?;
    }
    finish(out, size)?;
    out.extend_from_slice(&original.raw[span(c)..]);
    Ok(())
}

fn span(c: &Chunk<'_>) -> usize {
    8 + 4 * usize::from(c.list.is_some()) + c.data.len().next_multiple_of(2)
}

fn merge(
    out: &mut Vec<u8>,
    mut source: Vec<Record<'_>>,
    before: Vec<Record<'_>>,
    after: Vec<Record<'_>>,
    moved: &Moved<'_>,
) -> Result<()> {
    let base: HashMap<_, _> = before.iter().map(|r| (&r.key, r)).collect();
    let next: HashMap<_, _> = after.iter().map(|r| (&r.key, r)).collect();
    // Reorder whole layer records, including private fields and the views
    // that travel with them. Unrelated siblings retain their original slots.
    let retained = |r: &&Record<'_>| {
        r.chunk.is_list(b"Layr") && base.contains_key(&r.key) && next.contains_key(&r.key)
    };
    let order: Vec<_> = after.iter().filter(retained).map(|r| r.key.id).collect();
    if before
        .iter()
        .filter(retained)
        .map(|r| r.key.id)
        .ne(order.iter().copied())
    {
        let mut positions: HashMap<_, _> = source
            .iter()
            .enumerate()
            .filter(|(_, r)| retained(r))
            .map(|(i, r)| (r.key.id, i))
            .collect();
        let slots: Vec<_> = source
            .iter()
            .enumerate()
            .filter(|(_, r)| retained(r))
            .map(|(i, _)| i)
            .collect();
        if slots.len() != order.len() {
            return Err(format_error("cannot reorder missing layers"));
        }
        for (slot, id) in slots.into_iter().zip(order) {
            let other = positions[&id];
            positions.insert(source[slot].key.id, other);
            source.swap(slot, other);
        }
    }
    let present: HashSet<_> = source.iter().map(|r| &r.key).collect();
    let mut insertions: HashMap<_, Vec<_>> = HashMap::new();
    let has_layer_views = source.iter().any(|r| {
        r.chunk.is_list(b"DLay") && r.raw[span(r.chunk)..].starts_with(b"LIST\0\0\0\x04Ewst")
    });
    // Insert before the next surviving sibling, e.g. before DLay for layers
    // and before ADBE Group End for properties.
    let mut anchor = None;
    let mut missing_group = false;
    for record in after.iter().rev() {
        let key = &record.key;
        if present.contains(key) {
            anchor = Some(key);
            if !base.contains_key(key) && key.id != 0 {
                return Err(format_error("new id already present in source"));
            }
            missing_group = false;
        } else if base.get(key).is_none_or(|old| old.raw != record.raw)
            || (missing_group && record.chunk.is(b"tdmn"))
        {
            if base.contains_key(key) && key.id != 0 {
                return Err(format_error("source item or layer not found"));
            }
            insertions.entry(anchor).or_default().push(record);
            missing_group = !record.chunk.is(b"tdmn");
        }
    }
    let insert = |out: &mut Vec<u8>, key: Option<&Key>| -> Result<()> {
        for r in insertions.get(&key).into_iter().flatten().rev() {
            inserted(out, r, has_layer_views, moved)?;
        }
        Ok(())
    };
    for original in source {
        let key = &original.key;
        insert(out, Some(key))?;
        match (base.get(key), next.get(key)) {
            (Some(old), Some(new)) => edited(out, &original, old, new, moved)?,
            (Some(_), None) => {}
            (None, Some(_)) => return Err(format_error(format!("ambiguous insertion: {key:?}"))),
            _ => out.extend_from_slice(original.raw),
        }
    }
    insert(out, None)
}

// These structures mix model fields with private AE fields. Copy whole
// numbers (including zero bytes) but only changed bits of packed switches.
fn leaf(out: &mut Vec<u8>, tag: &[u8; 4], raw: &[u8], before: &[u8], after: &[u8]) -> Result<()> {
    let ranges: &[(usize, usize)] = match tag {
        b"head" => &[(12, 4), (16, 4)],
        b"idta" => &[(58, 1)],
        b"ldta" => &[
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
            (63, 1),
            (73, 1),
            (97, 1),
            (99, 1),
            (100, 2),
            (112, 1),
            (136, 8),
            (150, 4),
            (159, 1),
            (160, 8),
            (208, 4),
        ],
        b"opti" if after.starts_with(b"Soli") => &[(10, 4), (14, 4), (18, 4), (22, 4), (26, 256)],
        b"opti" if after.starts_with(b"png!") => &[(18, 4), (22, 4), (58, 264)],
        b"tdb4" => &[(12, 4)],
        b"nhed" => &[(15, 1)],
        b"nnhd" => &[(24, 1)],
        b"lhd3" => &[(8, 4), (12, 4), (16, 4), (20, 4), (24, 4), (28, 4)],
        _ => {
            out.extend_from_slice(after);
            return Ok(());
        }
    };
    if raw.len() < after.len() || before.len() != after.len() {
        return Err(format_error("incompatible AE record layout"));
    }
    let at = out.len();
    out.extend_from_slice(raw);
    let dst = &mut out[at..];
    for &(start, len) in ranges {
        let range = start..start + len;
        if after.len() < range.end {
            return Err(format_error("short AE record"));
        }
        if before[range.clone()] != after[range.clone()]
            && (tag != b"head" || raw[range.clone()] < after[range.clone()])
        {
            dst[range.clone()].copy_from_slice(&after[range]);
        }
    }
    let flags: &[usize] = match tag {
        b"idta" => &[23],
        b"ldta" => &[37, 38, 39],
        b"cdta" => &[139],
        b"tdb4" => &[5, 68, 79, 120],
        _ => &[],
    };
    for &i in flags {
        if i >= after.len() {
            return Err(format_error("short flag field"));
        }
        dst[i] ^= (dst[i] ^ after[i]) & (before[i] ^ after[i]);
    }
    Ok(())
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
