//! Which comps' Timeline panels were open when the project was saved, and
//! where their time indicators were, so that opening it shows them again.
//!
//! After each comp of an AE project there is how its Timeline panel is set
//! (`FEE `), then, as after each item, which views it has (`fvdv` to `fifl`;
//! measured in AE 26.2.1 and in 135 projects of earlier versions):
//!
//! | chunk | what |
//! | --- | --- |
//! | `seq ` in `FEE ` | at 42: its tab's place among those of the panel group, the render queue's counted too; at 26: the time shown, as in the comp's `cdta` at 44 |
//! | `fiop` | 1: it has a panel that is open |
//! | `ftts` | when it was last in front, counted: the higher, the later |
//! | `foac` | 1: its Timeline panel is open; then `fots` to `fovi` say which |
//! | `fiac` | 1: the Composition panel shows it; then `fits` to `fivi` |
//! | `fipc` | how many views it had, with their zoom, channel and so on |
//!
//! `fcid` in the project is the id of the comp in front, 0 for none.

use super::update::body;
use super::write::{OWN_ID, id_in, time_pair};
use super::{Fields, parse_chunks};
use crate::Interchange;

/// The comps that are open, by their ids in the AE project.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpenComps {
    /// In the order of their tabs, with the times of their time indicators in
    /// seconds.
    pub comps: Vec<(u32, f64)>,
    /// The one in front.
    pub active: Option<u32>,
}

impl OpenComps {
    /// Which of the tabs the comp `id` is.
    fn place(&self, id: u32) -> Option<usize> {
        self.comps.iter().position(|(comp, _)| *comp == id)
    }

    /// Within what the file's fractions leave of the times.
    fn is(&self, other: &Self) -> bool {
        let same = |((a, t), (b, u)): (&(u32, f64), &(u32, f64))| a == b && (t - u).abs() < 1e-6;
        self.active == other.active
            && self.comps.len() == other.comps.len()
            && self.comps.iter().zip(&other.comps).all(same)
    }
}

/// An item is a comp by this (`idta`).
const COMP: u16 = 4;

/// Where `seq ` has the tab's place, and the time that is shown.
const PLACE: usize = 42;
const SHOWN: usize = 26;

/// The `seq ` of a comp just made and opened in AE 26.2.1, but for these two.
/// (With it AE 26.2.1 puts the tabs in this order, wherever its render queue
/// is, and the comp `fcid` names in front.)
const TIMELINE: [u8; 74] = {
    let mut seq = [0; 74];
    // The width of the names at 12, the zoom at 24, what is shown at 53.
    (seq[10], seq[12], seq[13]) = (1, 0x01, 0xa9);
    (seq[24], seq[25]) = (0x02, 0x58);
    (seq[53], seq[61], seq[65]) = (0x83, 3, 1);
    seq
};

/// The id the comp has in the file `doc` was written to ([`super::with_ids`])
/// that has `id` in the project.
pub fn comp_in_file(doc: &Interchange, id: u32) -> Option<u32> {
    let comps = &doc.root("comps")?.children;
    let own = |t: &&bae_model::PrimTree| match t.spec.attrs.contains_key(OWN_ID) {
        true => id_in(t, OWN_ID),
        false => id_in(t, "ae:id"),
    };
    id_in(comps.iter().find(|t| own(t) == Some(id))?, "ae:id")
}

/// The open comps of the AE project `file`.
pub fn open_comps(file: &[u8]) -> OpenComps {
    // The tab's place, when it was in front, the comp and its time.
    type Found = (u32, u32, u32, f64);
    fn folder(items: &[super::Chunk<'_>], found: &mut Vec<Found>) {
        for (at, item) in items.iter().enumerate() {
            let Some(idta) = item.child(b"idta").filter(|_| item.is_list(b"Item")) else {
                continue;
            };
            if let Some(inner) = item.list_child(b"Sfdr") {
                folder(&inner.children, found);
            }
            let views = items[at + 1..].iter();
            let views: Vec<_> = views.take_while(|c| !c.is_list(b"Item")).collect();
            let of = |tag: &[u8; 4]| views.iter().find(|c| c.is(tag)).map(|c| Fields(c.data));
            let idta = Fields(idta.data);
            if idta.u16(0) == Some(COMP)
                && let Some(id) = idta.u32(16)
                && of(b"foac").and_then(|f| f.u8(0)) == Some(1)
            {
                let timeline = views.iter().find(|c| c.is_list(b"FEE "));
                let timeline = timeline.and_then(|c| c.child(b"seq "));
                let place = timeline.and_then(|c| Fields(c.data).u32(PLACE));
                let last = of(b"ftts").and_then(|f| f.u32(0)).unwrap_or(0);
                let now = item
                    .child(b"cdta")
                    .and_then(|c| Fields(c.data).ratio(20, 24));
                found.push((place.unwrap_or(0), last, id, now.unwrap_or(0.)));
            }
        }
    }
    let Ok(root) = body(file).and_then(|b| parse_chunks(b, 0)) else {
        return OpenComps::default();
    };
    let mut found = Vec::new();
    if let Some(items) = root.iter().find(|c| c.is_list(b"Fold")) {
        folder(&items.children, &mut found);
    }
    found.sort_by_key(|(place, last, ..)| (*place, *last));
    let front = root.iter().find(|c| c.is(b"fcid"));
    let front = front.and_then(|c| Fields(c.data).u32(0));
    OpenComps {
        active: front.filter(|front| found.iter().any(|(_, _, id, _)| id == front)),
        comps: found.into_iter().map(|(_, _, id, now)| (id, now)).collect(),
    }
}

/// `file` with `open` as its open comps. `None` where they are already.
pub fn with_open_comps(file: &[u8], open: &OpenComps) -> Option<Vec<u8>> {
    if open_comps(file).is(open) {
        return None;
    }
    let whole = body(file).ok()?;
    let mut out = file[..12].to_vec();
    for chunk in Raw(whole) {
        match chunk.tag {
            b"LIST" if chunk.data.starts_with(b"Fold") => {
                list(&mut out, b"Fold", |out| {
                    folder(&chunk.data[4..], open, out, 0)
                });
            }
            b"fcid" => leaf(&mut out, b"fcid", &open.active.unwrap_or(0).to_be_bytes()),
            _ => out.extend_from_slice(chunk.whole),
        }
    }
    let size = u32::try_from(out.len() - 8).ok()?;
    out[4..8].copy_from_slice(&size.to_be_bytes());
    out.extend_from_slice(&file[12 + whole.len()..]);
    Some(out)
}

/// A chunk with the bytes it takes in the file.
struct RawChunk<'a> {
    tag: &'a [u8],
    data: &'a [u8],
    whole: &'a [u8],
}

/// The chunks of a list.
struct Raw<'a>(&'a [u8]);

impl<'a> Iterator for Raw<'a> {
    type Item = RawChunk<'a>;

    fn next(&mut self) -> Option<RawChunk<'a>> {
        let len = Fields(self.0).u32(4)? as usize;
        let data = self.0.get(8..len.checked_add(8)?)?;
        let (whole, rest) = self.0.split_at((8 + len + (len & 1)).min(self.0.len()));
        self.0 = rest;
        Some(RawChunk {
            tag: &whole[..4],
            data,
            whole,
        })
    }
}

fn leaf(out: &mut Vec<u8>, tag: &[u8], data: &[u8]) {
    out.extend_from_slice(tag);
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(data);
    if data.len() & 1 == 1 {
        out.push(0);
    }
}

fn list(out: &mut Vec<u8>, kind: &[u8; 4], fill: impl FnOnce(&mut Vec<u8>)) {
    let from = out.len();
    out.extend_from_slice(b"LIST\0\0\0\0");
    out.extend_from_slice(kind);
    fill(out);
    let size = out.len() - from - 8;
    out[from + 4..from + 8].copy_from_slice(&(size as u32).to_be_bytes());
    if size & 1 == 1 {
        out.push(0);
    }
}

/// The items `raw` of a folder onto `out`, with the views of its comps as
/// `open` has them.
fn folder(raw: &[u8], open: &OpenComps, out: &mut Vec<u8>, depth: usize) {
    let mut chunks = Raw(raw).peekable();
    // The comp whose views come next, and how long it is.
    let mut comp = None;
    let mut duration = [0; 8];
    while let Some(chunk) = chunks.next() {
        if chunk.tag == b"LIST" && chunk.data.starts_with(b"Item") && depth < 64 {
            comp = None;
            list(out, b"Item", |out| {
                for part in Raw(&chunk.data[4..]) {
                    match part.tag {
                        b"idta" if Fields(part.data).u16(0) == Some(COMP) => {
                            comp = Fields(part.data).u32(16);
                            out.extend_from_slice(part.whole);
                        }
                        b"cdta" => {
                            let mut data = part.data.to_vec();
                            if let Some(d) = data.get(44..52) {
                                duration.copy_from_slice(d);
                            }
                            let of = |(id, _): &&(u32, f64)| Some(*id) == comp;
                            if let Some((_, now)) = open.comps.iter().find(of)
                                && data.len() >= 28
                            {
                                let base = Fields(&data).u32(8).unwrap_or(1);
                                time_pair(&mut data, 20, *now, base);
                            }
                            leaf(out, b"cdta", &data);
                        }
                        b"LIST" if part.data.starts_with(b"Sfdr") => {
                            list(out, b"Sfdr", |out| {
                                folder(&part.data[4..], open, out, depth + 1);
                            });
                        }
                        _ => out.extend_from_slice(part.whole),
                    }
                }
            });
        } else if let Some(place) = comp.and_then(|id| open.place(id))
            && chunk.tag == b"LIST"
            && let Some(timeline) = chunk.data.strip_prefix(b"FEE ")
        {
            list(out, b"FEE ", |out| {
                let mut seq = TIMELINE;
                seq[SHOWN..SHOWN + 8].copy_from_slice(&duration);
                let had = Raw(timeline).find(|c| c.tag == b"seq ");
                let mut seq = had.as_ref().map_or(&seq[..], |c| c.data).to_vec();
                if let Some(at) = seq.get_mut(PLACE..PLACE + 4) {
                    at.copy_from_slice(&(place as u32).to_be_bytes());
                }
                if had.is_none() {
                    // Without the first (what is unfolded: nothing) AE does
                    // not read the second.
                    leaf(out, b"otln", &[0; 4]);
                    leaf(out, b"seq ", &seq);
                }
                for part in Raw(timeline) {
                    match part.tag {
                        b"seq " => leaf(out, b"seq ", &seq),
                        _ => out.extend_from_slice(part.whole),
                    }
                }
            });
        } else if chunk.tag == b"fvdv"
            && let Some(id) = comp.take()
        {
            out.extend_from_slice(chunk.whole);
            let mut had = Vec::new();
            while let Some(part) = chunks.next_if(|c| c.tag.starts_with(b"f") && c.tag != b"fvdv") {
                had.push(part);
            }
            views(&had, id, open, out);
        } else {
            out.extend_from_slice(chunk.whole);
        }
    }
}

/// The views of the comp `id` onto `out`: `had`, with other panels open.
fn views(had: &[RawChunk<'_>], id: u32, open: &OpenComps, out: &mut Vec<u8>) {
    let of = |tag: &[u8]| had.iter().find(|c| c.tag == tag);
    let place = open.place(id);
    let front = place.is_some() && open.active == Some(id);
    leaf(out, b"fiop", &[u8::from(place.is_some())]);
    leaf(out, b"ftts", of(b"ftts").map_or(&[0; 4], |c| c.data));
    leaf(out, b"foac", &[u8::from(place.is_some())]);
    if let Some(place) = place {
        panel(
            out,
            [b"fots", b"fott", b"fovc", b"fovi"],
            "AE Timeline",
            place,
        );
    }
    leaf(out, b"fiac", &[u8::from(front)]);
    if front {
        let tags = [b"fits", b"fitt", b"fivc", b"fivi"];
        panel(out, tags, "AE Composition", 0);
    }
    let ours: [&[u8]; 12] = [
        b"fiop", b"ftts", b"foac", b"fots", b"fott", b"fovc", b"fovi", b"fiac", b"fits", b"fitt",
        b"fivc", b"fivi",
    ];
    for rest in had.iter().filter(|c| !ours.contains(&c.tag)) {
        out.extend_from_slice(rest.whole);
    }
}

/// An open panel: the length of its name, the name, 1, and its number among
/// the panels of its kind.
fn panel(out: &mut Vec<u8>, [size, name, one, number]: [&[u8; 4]; 4], is: &str, place: usize) {
    leaf(out, size, &(is.len() as u16).to_be_bytes());
    leaf(out, name, is.as_bytes());
    leaf(out, one, &1u16.to_be_bytes());
    leaf(out, number, &(place as u32).to_be_bytes());
}
