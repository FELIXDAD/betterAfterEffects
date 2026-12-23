//! What a text's data (`btdk`) says of each font besides its name: the script
//! it is for (`/1`, left out for Latin) and the kind of its outlines (`/2`).
//! After Effects finds a font by all three; with others than its own it takes
//! the font for missing, though it draws the text. The writer knows no fonts
//! and writes Latin TrueType, and no version (`/5`), which After Effects does.

/// The script and the kind of outlines of the font of a PostScript name;
/// `None`: not known.
pub type FontRecord<'a> = dyn FnMut(&str) -> Option<[u8; 2]> + 'a;

/// How the writer ends a font's record.
const PLAIN: &[u8] = b") /2 1 >> >> >> ";

/// `file` with the records of BAE's fonts as `record` says they are; `None`
/// when that changes nothing. Records After Effects wrote stay as they are.
pub fn with_font_records(file: &[u8], record: &mut FontRecord<'_>) -> Option<Vec<u8>> {
    let size = file.get(4..8)?;
    let end = 8 + u32::from_be_bytes(size.try_into().ok()?) as usize;
    let mut out = file.get(..12)?.to_vec();
    if !lists(file.get(12..end)?, &mut out, record, 0) {
        return None;
    }
    let size = u32::try_from(out.len() - 8).ok()?;
    out[4..8].copy_from_slice(&size.to_be_bytes());
    out.extend_from_slice(&file[end..]);
    Some(out)
}

/// The chunks `raw` with their texts' records, onto `out`; whether any changed.
fn lists(raw: &[u8], out: &mut Vec<u8>, record: &mut FontRecord<'_>, depth: usize) -> bool {
    let (mut at, mut changed) = (0, false);
    while depth < 64
        && let Some(head) = raw.get(at..at + 8)
        && let len = u32::from_be_bytes([head[4], head[5], head[6], head[7]]) as usize
        && let Some(data) = raw.get(at + 8..(at + 8).saturating_add(len))
    {
        let end = at + 8 + len;
        let next = (end + (len & 1)).min(raw.len());
        if head.starts_with(b"LIST") && len >= 4 {
            let from = out.len();
            out.extend_from_slice(&raw[at..at + 12]);
            changed |= if data.starts_with(b"btdk") {
                text(&data[4..], out, record)
            } else {
                lists(&data[4..], out, record, depth + 1)
            };
            let size = out.len() - from - 8;
            out[from + 4..from + 8].copy_from_slice(&(size as u32).to_be_bytes());
            if size & 1 == 1 {
                out.push(0);
            }
        } else {
            out.extend_from_slice(&raw[at..next]);
        }
        at = next;
    }
    out.extend_from_slice(&raw[at..]);
    changed
}

/// A text's data `raw` with its fonts' records, onto `out`.
fn text(raw: &[u8], out: &mut Vec<u8>, record: &mut FontRecord<'_>) -> bool {
    const START: &[u8] = b"/CoolTypeFont /0 << /0 (\xfe\xff";
    let (mut at, mut changed) = (0, false);
    while let Some(start) = find(&raw[at..], START) {
        let name = at + start + START.len();
        out.extend_from_slice(&raw[at..name]);
        at = name;
        // (No PostScript name has anything the string would have to escape.)
        let Some(len) = find(&raw[name..], b")") else {
            break;
        };
        let units = raw[name..name + len].as_chunks::<2>().0;
        let units: Vec<u16> = units.iter().map(|b| u16::from_be_bytes(*b)).collect();
        let end = name + len;
        if raw[end..].starts_with(PLAIN)
            && let Ok(font) = String::from_utf16(&units)
            && let Some([script, kind]) = record(&font).filter(|r| *r != [0, 1])
        {
            out.extend_from_slice(&raw[name..end]);
            let script = match script {
                0 => String::new(),
                script => format!(" /1 {script}"),
            };
            out.extend_from_slice(format!("){script} /2 {kind} >> >> >> ").as_bytes());
            at = end + PLAIN.len();
            changed = true;
        }
    }
    out.extend_from_slice(&raw[at..]);
    changed
}

fn find(raw: &[u8], what: &[u8]) -> Option<usize> {
    raw.windows(what.len()).position(|w| w == what)
}
