//! The After Effects a project file is of. `head` begins with the generation of
//! the format, then has the version that wrote the file; from the generation AE
//! knows how long each record is and what is there. A file of an old one with a
//! record of a new one's length is a "chunk in file too big" (#2499), so a file
//! is all of one generation: [`current`] makes one of AE 26 of an older one, as
//! AE 26 does when it opens it.
//!
//! The other way, [`for_older`] makes a copy for AE 25, 24 or 23 of it, as AE 26
//! does with Save a Copy As 25.x and 24.x.
//!
//! What differs from one to the next was found with files of AE 15.0 to 26.0
//! and AE 26.2.1, which was given each with one thing left out. The table is in
//! `docs/reference/ae/aep-versions.md`.

use std::collections::HashMap;

use super::footage_colors;
use super::write::{Chunks, classic_3d};
use super::{Chunk, Fields, format_error, parse_chunks, update::body};
use crate::Error;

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

/// An After Effects before 26 a copy of the project can be made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Older {
    V23,
    V24,
    V25,
}

impl Older {
    /// In the menu's order.
    pub const ALL: [Older; 3] = [Older::V25, Older::V24, Older::V23];

    /// As the menu calls it.
    pub fn name(self) -> &'static str {
        match self {
            Older::V25 => "25.x",
            Older::V24 => "24.x",
            Older::V23 => "23.x",
        }
    }

    /// The one called `name`: "24.x" or "24".
    pub fn named(name: &str) -> Option<Older> {
        let is = |v: &Older| v.name() == name || v.name().strip_suffix(".x") == Some(name);
        Older::ALL.into_iter().find(is)
    }

    /// The format and version in `head`: of the last one of each. For 25 and 24
    /// AE 26.2.1 writes these; AE 23.6 has the third in its own files.
    fn head(self) -> [u32; 2] {
        match self {
            Older::V25 => [0x0060_0009, 0x0f8b_0661],
            Older::V24 => [0x005f_0006, 0x0f83_0641],
            Older::V23 => [0x005e_0009, 0x0b3b_063e],
        }
    }

    /// Whether it has no property `name`, which came after it.
    fn lacks(self, name: &str) -> Option<Newer> {
        let (what, before) = match name {
            "ADBE Displacement Options" => (Newer::Displacement, Older::V25),
            "ADBE SphereInvertSliceStrm"
            | "ADBE TorusInvertSliceStrm"
            | "ADBE ConeInvertSliceStrm"
            | "ADBE CylinderInvertSliceStrm" => (Newer::InvertSlice, Older::V25),
            "ADBE3D Material Parade" | "ADBE3D Para Mat Parade" => (Newer::Materials, Older::V24),
            "ADBE Shadow Color" => (Newer::ShadowColor, Older::V23),
            "ADBE Light Env Atom"
            | "ADBE Light Backgd Visible"
            | "ADBE Light Backgd Opacity"
            | "ADBE Light Backgd Blur" => (Newer::EnvironmentLight, Older::V23),
            _ => return None,
        };
        (self <= before).then_some(what)
    }
}

/// What came with a later After Effects than a copy is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Newer {
    /// Displacement of a mesh (AE 26).
    Displacement,
    /// Invert Slice of a mesh (AE 26).
    InvertSlice,
    /// The materials of a mesh or a 3D model (AE 25).
    Materials,
    /// The colors a movie says it is in: Rec.709 Gamma 2.4 is assigned to it (AE 25).
    MovieColors,
    /// The color of the shadows a layer casts (AE 24).
    ShadowColor,
    /// An environment light, a 3D model or a mesh: an empty layer with its name and
    /// its transform is in its place (AE 24, the mesh 26).
    EnvironmentLight,
    Model,
    Mesh,
    /// The Advanced 3D renderer: Classic 3D is chosen (AE 24).
    Advanced3d,
    /// A mesh in a copy for 25.x or 24.x: AE 26 leaves it there, and so does BAE.
    /// Nobody has seen yet whether those open it.
    MeshKept,
}

/// Something of the project that is not in a copy for an older After Effects, and
/// where it is: a comp, a comp and a layer (`Comp › Layer`) or a footage item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotThere {
    pub place: String,
    pub what: Newer,
}

/// `file`, one of AE 26, as a file of an older After Effects, and what is not in it.
/// What an older one does not know would not hurt it, but for a kind of layer: with one
/// of those it opens nothing of the project.
pub fn for_older(file: &[u8], to: Older) -> Result<(Vec<u8>, Vec<NotThere>), Error> {
    let inside = body(file)?;
    let chunks = parse_chunks(inside, 0)?;
    let find = |id: &[u8; 4]| chunks.iter().find(|c| c.is(id)).map(|c| c.data);
    let mut copy = OlderCopy {
        to,
        names: HashMap::new(),
        managed: find(b"cpid").is_some_and(|id| id.iter().any(|b| *b != 255)),
        item: String::new(),
        layer: None,
        replaced: false,
        lost: Vec::new(),
    };
    copy.name(&chunks);
    let mut out = Chunks(file[..12].to_vec());
    for c in &chunks {
        if c.is(b"head") {
            let own = c.data.get(8..).ok_or_else(|| format_error("no head"))?;
            let [format, version] = to.head().map(u32::to_be_bytes);
            out.leaf(b"head", &[&format[..], &version, own].concat());
        } else {
            copy.write(c, &mut out);
        }
    }
    let len = u32::try_from(out.0.len() - 8).map_err(|_| format_error("RIFX exceeds 4 GiB"))?;
    out.0[4..8].copy_from_slice(&len.to_be_bytes());
    out.0.extend_from_slice(&file[12 + inside.len()..]);
    Ok((out.0, copy.lost))
}

struct OlderCopy {
    to: Older,
    /// Of the items, by their ids.
    names: HashMap<u32, String>,
    /// Whether the project manages colors.
    managed: bool,
    /// The item and the layer the chunks are of.
    item: String,
    layer: Option<String>,
    /// The layer is an empty one in the copy: what it had is not told one by one.
    replaced: bool,
    lost: Vec<NotThere>,
}

impl OlderCopy {
    fn name(&mut self, chunks: &[Chunk<'_>]) {
        for c in chunks.iter().filter(|c| c.list.is_some()) {
            if c.is_list(b"Item") {
                let id = c.child(b"idta").and_then(|d| Fields(d.data).u32(16));
                self.names.extend(id.map(|id| (id, name_of(c))));
            }
            if matches!(c.list.as_ref(), Some(b"Fold" | b"Item" | b"Sfdr")) {
                self.name(&c.children);
            }
        }
    }

    fn loses(&mut self, what: Newer) {
        let place = match &self.layer {
            Some(layer) => format!("{} › {layer}", self.item),
            None => self.item.clone(),
        };
        let one = NotThere { place, what };
        if !self.lost.contains(&one) {
            self.lost.push(one);
        }
    }

    fn write(&mut self, c: &Chunk<'_>, out: &mut Chunks) {
        let mut inside = Chunks::default();
        match c.list.as_ref() {
            None => return out.leaf(&c.id, c.data),
            Some(b"btdk") => inside.0.extend_from_slice(c.data),
            Some(b"Item") => {
                let around = std::mem::replace(&mut self.item, name_of(c));
                self.write_all(&c.children, &mut inside);
                self.item = around;
            }
            Some(b"Layr") => self.layer(c, &mut inside),
            Some(b"tdgp") => self.group(&c.children, &mut inside),
            Some(b"CLRS") if self.to <= Older::V24 => self.colors(c, &mut inside),
            Some(b"Pin ") if self.to <= Older::V24 => self.source(c, &mut inside),
            Some(b"PRin") if self.to <= Older::V23 && is_advanced_3d(c) => {
                self.loses(Newer::Advanced3d);
                inside = classic_3d();
            }
            Some(b"CCtl") if self.to <= Older::V23 => {
                for c in c.children.iter().filter(|c| !c.is(b"CTov")) {
                    self.write(c, &mut inside);
                }
            }
            Some(_) => self.write_all(&c.children, &mut inside),
        }
        out.list(c.list.as_ref().expect("a list"), inside);
    }

    fn write_all(&mut self, chunks: &[Chunk<'_>], out: &mut Chunks) {
        for c in chunks {
            self.write(c, out);
        }
    }

    fn layer(&mut self, layer: &Chunk<'_>, out: &mut Chunks) {
        const LIGHT: u8 = 1;
        const SHAPE: u8 = 4;
        const MODEL: u8 = 5;
        const MESH: u8 = 7;
        const ENVIRONMENT: u8 = 4;
        let record = layer.child(b"ldta").map_or(&[][..], |d| d.data);
        let at = |i: usize| record.get(i).copied().unwrap_or(0);
        let source = Fields(record).u32(40).and_then(|id| self.names.get(&id));
        let own = layer.utf8().filter(|name| !name.is_empty());
        let name = own.or(source.cloned()).unwrap_or_default();
        self.layer = Some(name.clone());
        let newer = match at(131) {
            MESH => Some(Newer::Mesh),
            MODEL => Some(Newer::Model),
            LIGHT if at(139) == ENVIRONMENT => Some(Newer::EnvironmentLight),
            _ => None,
        };
        let replaced = newer.filter(|_| self.to <= Older::V23);
        if let Some(what) = replaced {
            self.loses(what);
        } else if newer == Some(Newer::Mesh) {
            self.loses(Newer::MeshKept);
        }
        self.replaced = replaced.is_some();
        let mut named = false;
        for c in &layer.children {
            if replaced.is_some() && c.is(b"ldta") && record.len() > 139 {
                // A shape layer without a shape: it needs no source.
                let mut record = record.to_vec();
                record[131] = SHAPE;
                record[139] = 0;
                record[40..44].fill(0);
                record[39] |= 0x80;
                out.leaf(b"ldta", &record);
            } else if replaced.is_some() && c.is(b"Utf8") && !named {
                out.text(&name);
                named = true;
            } else {
                self.write(c, out);
            }
        }
        self.layer = None;
        self.replaced = false;
    }

    /// A property group: each name (`tdmn`) and what follows it.
    fn group(&mut self, chunks: &[Chunk<'_>], out: &mut Chunks) {
        let mut at = 0;
        while let Some(c) = chunks.get(at) {
            at += 1;
            let name = c.is(b"tdmn").then(|| Fields(c.data).cstr(0, c.data.len()));
            let Some(name) = name else {
                self.write(c, out);
                continue;
            };
            let after = &chunks[at..];
            let len = after.iter().take_while(|c| !c.is(b"tdmn")).count();
            if let Some(what) = self.to.lacks(&name) {
                let of_layer = self.layer.is_some() && !self.replaced;
                // (Only an environment light has something in these.)
                let told = of_layer && what != Newer::EnvironmentLight;
                if told && after[..len].iter().any(|c| is_set(&name, c)) {
                    self.loses(what);
                }
                at += len;
                continue;
            }
            // What a layer gives the text a comp publishes had this name until 25.
            if self.to <= Older::V24 && name == "ADBE EP Text Document" {
                let mut name = [0; 40];
                name[..18].copy_from_slice(b"ADBE Text Document");
                out.leaf(b"tdmn", &name);
            } else {
                self.write(c, out);
            }
        }
    }

    /// A source. In its record a byte says 8 since 25 of what the importer reads itself.
    fn source(&mut self, source: &Chunk<'_>, out: &mut Chunks) {
        for c in &source.children {
            if c.is(b"sspc") && c.data.get(112) == Some(&8) {
                let mut record = c.data.to_vec();
                record[112] = 0;
                out.leaf(b"sspc", &record);
            } else {
                self.write(c, out);
            }
        }
    }

    /// The colors of a source: before AE 25 a movie did not say its own, Rec.709
    /// Gamma 2.4 was assigned to it.
    fn colors(&mut self, colors: &Chunk<'_>, out: &mut Chunks) {
        let text_after = |id: &[u8; 4]| {
            let at = colors.children.iter().position(|c| c.is(id))?;
            let next = colors.children.get(at + 1).filter(|c| c.is(b"Utf8"))?;
            (!next.data.is_empty()).then_some(next.data)
        };
        let json = |text: &[u8]| serde_json::from_slice::<serde_json::Value>(text).ok();
        let own = text_after(b"Mcsp");
        let movie = own
            .and_then(json)
            .is_some_and(|j| j["baseProfileType"] == 1);
        let as_project = colors.child(b"ipws").is_some_and(|c| c.data == [1]);
        let none = own.is_none() && text_after(b"ocsp").is_none() && !as_project;
        let assign = movie || none;
        if movie && self.managed {
            self.loses(Newer::MovieColors);
        }
        let assigned = assign
            .then(|| footage_colors::profile("Rec.709 Gamma 2.4"))
            .flatten();
        let assigned = assigned.map(String::into_bytes);
        let given = assigned.as_deref().or(text_after(b"ocsp"));
        let id = given.and_then(json).and_then(|j| {
            footage_colors::id_of(j["baseColorProfile"]["colorProfileName"].as_str()?)
        });
        let mut mark = &[][..];
        for c in &colors.children {
            let before = std::mem::replace(&mut mark, &c.id[..]);
            // (The JSON after a mark goes with it.)
            let of = if c.is(b"Utf8") { before } else { &c.id[..] };
            match of {
                b"hdrm" => {}
                b"mcsp" if movie => {}
                b"Mcsp" if movie && c.is(b"Utf8") => out.text(""),
                b"ocsp" if c.is(b"Utf8") => out.leaf(b"Utf8", given.unwrap_or(c.data)),
                b"apid" if c.data == [255; 16] && id.is_some() => {
                    out.leaf(b"apid", &id.expect("is some"));
                }
                _ => out.leaf(&c.id, c.data),
            }
        }
    }
}

/// What an item is called: a file nobody gave another name, by its own.
fn name_of(item: &Chunk<'_>) -> String {
    let own = item.utf8().filter(|name| !name.is_empty());
    own.or_else(|| {
        let alias = item.list_child(b"Pin ")?.list_child(b"Als2")?;
        let file = footage_colors::file_of(alias)?;
        Some(file.rsplit(['/', '\\']).next()?.to_owned())
    })
    .unwrap_or_default()
}

fn is_advanced_3d(renderer: &Chunk<'_>) -> bool {
    let name = renderer.child(b"prin").map(|p| Fields(p.data).cstr(4, 48));
    name.is_some_and(|n| n == "ADBE Calder")
}

/// Whether the property `name` is not at what it is of a new layer: a copy without it
/// looks different.
fn is_set(name: &str, value: &Chunk<'_>) -> bool {
    // A key or an expression.
    let moves = |c: &Chunk<'_>| c.list_child(b"list").is_some() || c.child(b"Utf8").is_some();
    let number = |c: &Chunk<'_>, i: usize| Fields(c.child(b"cdat")?.data).f64(8 * i);
    match name {
        // Of its intensity, 100, and its subdivisions, 0.
        "ADBE Displacement Options" => {
            let mut name = String::new();
            value.children.iter().any(|c| {
                if c.is(b"tdmn") {
                    name = Fields(c.data).cstr(0, c.data.len());
                }
                let usual = if name == "ADBE Displacement Intensity" {
                    100.
                } else {
                    0.
                };
                c.is_list(b"tdbs") && (moves(c) || number(c, 0).is_some_and(|v| v != usual))
            })
        }
        // Black: alpha, red, green, blue.
        "ADBE Shadow Color" => {
            moves(value) || (1..4).any(|i| number(value, i).is_some_and(|v| v != 0.))
        }
        _ if name.ends_with("InvertSliceStrm") => {
            moves(value) || number(value, 0).is_some_and(|v| v != 0.)
        }
        _ => true,
    }
}
